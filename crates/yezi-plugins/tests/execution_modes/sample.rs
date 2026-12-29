use super::process::{self, Process};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
    time::sleep,
};
use yezi_plugins::{
    Access, Action, Error, Events, Evidence, Plugins, Policy, Provider, PublicApp, Reference,
    Reply, Result, SelectionEvidence,
};

#[derive(Copy, Clone, Debug)]
pub enum Mode {
    Shared,
    Container,
    Wasm,
}

pub struct Reading {
    pub counts: [u32; 3],
    pub probe: Value,
    pub setup_us: u128,
    pub start_us: u128,
    pub peak_kib: usize,
    pub cancel_us: u128,
    pub stopped: bool,
}

struct Synthetic;
impl Events for Synthetic {
    fn changed(&self, _: u64) {}
}
impl Provider for Synthetic {
    fn resolve(&self, _: &Reference) -> Result<Evidence> {
        Err(Error::Denied)
    }
    fn project(&self, ids: &[String]) -> Result<SelectionEvidence> {
        if ids != IDS {
            return Err(Error::Denied);
        }
        let apps = ids
            .iter()
            .zip(LICENSES)
            .map(|(id, license)| PublicApp {
                id: id.clone(),
                name: id.clone(),
                release_repo: id.clone(),
                license: license.map(Into::into),
                description: String::new(),
                description_en: None,
                latest_version: None,
                platforms: None,
                published_at: None,
                release_id: None,
            })
            .collect();
        Ok(SelectionEvidence {
            apps,
            account: "fixture-account".into(),
            session: "isolated".into(),
        })
    }
}

const IDS: [&str; 4] = ["demo/a", "demo/b", "demo/c", "demo/d"];
const LICENSES: [Option<&str>; 4] = [Some("MIT"), Some("MPL-2.0"), Some("MIT"), None];

pub struct Lab {
    mode: Mode,
    root: tempfile::TempDir,
    bin: PathBuf,
    hits: Arc<AtomicUsize>,
    gateway: JoinHandle<()>,
    version: String,
}

impl Lab {
    pub async fn prepare(mode: Mode) -> Self {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("program");
        fs::create_dir_all(bin.join("out")).unwrap();
        let exe = bin.join("bun.exe");
        let policy = yezi_net::config::ProjectConfig::default().plugins;
        let expected = &policy["windows-x86_64"];
        fs::copy(std::env::var_os("YEZI_TEST_BUN_EXE").unwrap(), &exe).unwrap();
        assert_eq!(
            yezi_model::sha256_digest_hex(&fs::read(&exe).unwrap()),
            expected["binary"].as_str().unwrap()
        );
        let version = expected["version"].as_str().unwrap().to_owned();
        let local = root.path().join("local");
        let peer = root.path().join("peer");
        let own = bin.join("own");
        for file in [&local, &peer, &own] {
            fs::write(file, "fixture").unwrap()
        }
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/empty", socket.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let count = hits.clone();
        let gateway = tokio::spawn(async move {
            while let Ok((mut connection, _)) = socket.accept().await {
                let mut data = Vec::new();
                while !data.ends_with(b"\r\n\r\n") {
                    assert!(data.len() < 8192);
                    let n = connection.read_buf(&mut data).await.unwrap();
                    assert!(n > 0);
                }
                assert!(data.starts_with(b"GET /empty HTTP/1.1\r\n"));
                count.fetch_add(1, Ordering::Relaxed);
                connection
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 7\r\n\r\nfixture",
                    )
                    .await
                    .unwrap();
            }
        });
        let config = json!({
            "endpoint":endpoint,"own":own,"local":local,"peer":peer,
            "testWrite":root.path().join("test-write"),
            "step":bin.join("out/step"), "started":bin.join("out/started"), "late":bin.join("out/late"),
        });
        fs::write(bin.join("bun.exe.lab.json"), config.to_string()).unwrap();
        fs::write(bin.join("sample.ts"), include_str!("sample.ts")).unwrap();
        fs::write(bin.join("run.ts"), include_str!("run.ts")).unwrap();
        fs::write(bin.join("module.ts"), include_str!("module.ts")).unwrap();
        let items: Vec<_> = IDS
            .iter()
            .zip(LICENSES)
            .map(|(name, license)| json!({"name":name,"license":license}))
            .collect();
        fs::write(bin.join("items.json"), json!(items).to_string()).unwrap();
        fs::write(bin.join("bunfig.toml"), "[install]\nauto = \"disable\"\n").unwrap();
        let built=std::process::Command::new(&exe).current_dir(&bin).env_clear()
            .env("SystemRoot",std::env::var_os("SystemRoot").unwrap()).env("TEMP",bin.join("out")).env("USERPROFILE",bin.join("out"))
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .args(["--no-install","--no-env-file","-e",
                r#"const compiler=new Bun.Transpiler({loader:"ts"}); await Bun.write("sample.js",compiler.transformSync(await Bun.file("sample.ts").text()))"#])
            .status().unwrap();
        assert!(built.success());
        let mut zip = zip::ZipWriter::new(fs::File::create(root.path().join("trial.zip")).unwrap());
        for (name, content) in [
            (
                "plugin.json",
                include_str!("../../../../tests/fixtures/plugins/licenses-v2.json").to_owned(),
            ),
            (
                "index.js",
                fs::read_to_string(bin.join("sample.js")).unwrap(),
            ),
            ("README.md", "Local lab".into()),
            ("LICENSE", "MIT".into()),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let sha = |path: PathBuf| yezi_model::sha256_digest_hex(&fs::read(path).unwrap());
        match mode {
            Mode::Shared => {
                println!("FIXTURE shared.zip {}", sha(root.path().join("trial.zip")));
                println!("FIXTURE shared.js {}", sha(bin.join("sample.js")));
            }
            Mode::Container => println!("FIXTURE container.js {}", sha(bin.join("sample.js"))),
            Mode::Wasm => println!("FIXTURE module.ts {}", sha(bin.join("module.ts"))),
        }
        Self {
            mode,
            root,
            bin,
            hits,
            gateway,
            version,
        }
    }

    pub async fn measure(&self) -> Reading {
        let write = self.root.path().join("test-write");
        let out = self.bin.join("out");
        for file in [
            write.clone(),
            out.join("ready"),
            out.join("access"),
            out.join("started"),
        ] {
            if file.exists() {
                fs::remove_file(file).unwrap()
            }
        }
        let initial = self.hits.load(Ordering::Relaxed);
        let result = match self.mode {
            Mode::Shared => self.shared().await,
            _ => self.independent().await,
        };
        assert!(!out.join("late").exists());
        assert_eq!(write.exists(), result.probe["write"] == true);
        assert_eq!(
            self.hits.load(Ordering::Relaxed) - initial,
            usize::from(result.probe["loopback"] == true)
        );
        result
    }

    async fn independent(&self) -> Reading {
        let setup = Instant::now();
        let container = matches!(self.mode, Mode::Container)
            .then(|| process::Container::grant_fixture(&self.bin));
        let setup_us = setup.elapsed().as_micros();
        let start = Instant::now();
        let (job, process) = process::start(&self.bin, container.as_ref());
        let counts =
            serde_json::from_value(report(&self.bin.join("out/ready"), &process).await).unwrap();
        let start_us = start.elapsed().as_micros();
        let probe = report(&self.bin.join("out/access"), &process).await;
        let peak_kib = process.peak_kib();
        assert!(!process.stopped(0));
        let cancel = Instant::now();
        drop(job);
        let stopped = process.stopped(3000);
        Reading {
            counts,
            setup_us,
            start_us,
            peak_kib,
            probe,
            stopped,
            cancel_us: cancel.elapsed().as_micros(),
        }
    }

    pub async fn finish(self) {
        self.gateway.abort();
        assert!(self.gateway.await.unwrap_err().is_cancelled());
        self.root.close().unwrap();
    }
}

async fn report(file: &Path, process: &Process) -> Value {
    for _ in 0..1200 {
        if let Some(value) = fs::read(file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
        {
            return value;
        }
        assert!(
            !process.stopped(0),
            "runner exited before reply: {:#x}",
            process.exit_code()
        );
        sleep(Duration::from_millis(2)).await;
    }
    panic!("no runner report");
}

impl Lab {
    async fn shared(&self) -> Reading {
        let setup = Instant::now();
        let profile = tempfile::tempdir_in(self.root.path()).unwrap();
        let runtime = profile
            .path()
            .join("plugins/preview/runtime")
            .join(&self.version);
        fs::create_dir_all(&runtime).unwrap();
        for name in ["bun.exe", "bun.exe.lab.json"] {
            fs::copy(self.bin.join(name), runtime.join(name)).unwrap();
        }
        let plugins = Plugins::new(
            profile.path().to_owned(),
            "preview",
            self.root.path().join("empty"),
            Policy::default(),
            Arc::new(Synthetic),
            Arc::new(Synthetic),
        );
        let Reply::Preview(package) = plugins
            .dispatch(Action::Preview {
                path: self.root.path().join("trial.zip"),
            })
            .await
            .unwrap()
        else {
            panic!()
        };
        plugins
            .dispatch(Action::Install {
                token: package.token,
                enable: true,
            })
            .await
            .unwrap();
        assert!(plugins.snapshot().runtime.pid.is_none());
        let command = |label: &str, step: &str| {
            fs::write(self.bin.join("out/step"), step).unwrap();
            let request = Action::Select {
                id: package.id.clone(),
                command: "group".into(),
                current: IDS[0].into(),
                items: IDS.iter().map(|id| id.to_string()).collect(),
                locale: "en-US".into(),
                request: label.into(),
            };
            let s = &plugins;
            async move {
                let Reply::Prompt(prompt) = s.dispatch(request).await.unwrap() else {
                    panic!()
                };
                Action::Run {
                    permit: prompt.permit,
                    access: Access::Once,
                }
            }
        };
        let value = |reply| {
            let Reply::Selection(v) = reply else { panic!() };
            serde_json::from_str::<Value>(v.output["content"].as_str().unwrap()).unwrap()
        };
        let initial = command("initial", "count").await;
        let setup_us = setup.elapsed().as_micros();
        let start = Instant::now();
        let counts =
            serde_json::from_value(value(plugins.dispatch(initial).await.unwrap())).unwrap();
        let start_us = start.elapsed().as_micros();
        let pid = plugins.snapshot().runtime.pid.unwrap();
        let process = Process::observe(pid);
        let probe = value(
            plugins
                .dispatch(command("lab-probe", "inspect").await)
                .await
                .unwrap(),
        );
        let peak_kib = process.peak_kib();
        let marker = self.bin.join("out/started");
        let started = || async {
            while fs::read(&marker).ok().as_deref() != Some(&b"pending"[..]) {
                sleep(Duration::from_millis(3)).await;
            }
        };
        let pending = command("lab-pending", "pending").await;
        let (result, cancel) = tokio::join!(plugins.dispatch(pending), async {
            started().await;
            let cancel = Instant::now();
            plugins
                .dispatch(Action::Cancel {
                    request: "lab-pending".into(),
                })
                .await
                .unwrap();
            cancel
        });
        assert!(matches!(result, Err(Error::Cancelled)));
        let cancel_us = cancel.elapsed().as_micros();
        assert_eq!(
            value(
                plugins
                    .dispatch(command("user-retry", "count").await)
                    .await
                    .unwrap()
            ),
            json!(counts)
        );
        assert_eq!(plugins.snapshot().runtime.pid, Some(pid));
        fs::remove_file(&marker).unwrap();
        let pending = command("lab-shutdown", "pending").await;
        let (result, ()) = tokio::join!(plugins.dispatch(pending), async {
            started().await;
            plugins.shutdown().await;
        });
        assert!(result.is_err());
        assert!(plugins.snapshot().runtime.pid.is_none());
        Reading {
            counts,
            setup_us,
            start_us,
            peak_kib,
            probe,
            cancel_us,
            stopped: process.stopped(3000),
        }
    }
}
