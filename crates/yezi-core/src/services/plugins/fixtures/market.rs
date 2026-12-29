//! The pinned client tests use one publication sequence and two shell adapters.
use super::*;
use crate::{config::ReleaseChannel, runtime::BootstrapOptions};
use serde_json::Value;
use std::path::Path;

pub struct Lab {
    pub core: Arc<CoreRuntime>,
    pub id: String,
    fixture: Value,
}

impl Lab {
    pub fn open(dir: &Path, handle: tokio::runtime::Handle, channel: ReleaseChannel) -> Self {
        let file =
            std::env::var_os("YEZI_TEST_MARKET").expect("run test-windows-plugin-market.ps1");
        let fixture: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        let field = |key: &str| fixture[key].as_str().expect("fixture field");
        let policy = Policy::default()
            .isolated_market(field("source"), field("root"), field("official"))
            .unwrap();
        let mut options = BootstrapOptions::new(handle).with_channel(channel);
        options.data_dir = Some(dir.to_owned());
        options.background_tasks = false;
        options.register_protocol = false;
        options.init_logger = false;
        let core = CoreRuntime::with_plugin_policy(CoreRuntime::prepare(options), policy).unwrap();
        Self {
            core,
            id: field("id").to_owned(),
            fixture,
        }
    }
}

impl Lab {
    pub fn exercise(&self, mut call: impl FnMut(Value) -> Value) {
        let snapshot = || json!({"action":"snapshot"});
        let refresh = || json!({"action":"refresh_market"});
        let before = call(snapshot());
        assert_eq!(before["market"]["state"], "idle");
        assert_eq!(before["discovery"].as_array().unwrap().len(), 4);
        for item in before["discovery"].as_array().unwrap() {
            let package = &item["package"];
            assert_eq!(package["source"], "bundled");
            assert_eq!(
                package["digest"],
                self.fixture["bundled"][package["manifest"]["id"].as_str().unwrap()]
            );
        }
        call(refresh());
        let first = call(snapshot());
        assert_eq!(first["market"]["state"], "verified");
        assert_eq!(first["market"]["sequence"], 1);
        assert_eq!(first["plugins"], json!({}));
        for (name, reason) in self.fixture["denied"].as_object().unwrap() {
            assert_eq!(
                first["market"]["notices"][name]["reason"], *reason,
                "{name}"
            );
        }
        let id = &self.id;
        let review = |id: &str, digest: &Value, request: &str| json!({"action":"download","id":id,"digest":digest,"request":request});
        let install =
            |item: &Value| json!({"action":"install","token":item["token"],"enable":true});
        let remove = |id: &str| json!({"action":"remove","id":id,"purge":true});
        let v1 = call(review(id, &self.fixture["one"], "v1"));
        assert_eq!(v1["package"]["manifest"]["api"], 1);
        assert_eq!(
            v1["package"]["capabilities"],
            json!(["content.readme", "result.markdown", "result.text"])
        );
        assert_eq!(call(snapshot())["plugins"], json!({}));
        call(install(&v1));
        assert!(self.core.plugins.snapshot().runtime.pid.is_none());
        provision_runtime(&self.core);
        let [readme, _] = seed(&self.core);
        let ask = |request: &str| {
            json!({"action":"authorize","id":id,"command":"echo","request":request,"locale":"en-US",
            "reference":{"appId":readme.app_id,"language":"","kind":"readme","digest":readme.digest}})
        };
        let run =
            |p: &Value, access: &str| json!({"action":"run","permit":p["permit"],"access":access});
        let prompt = call(ask("original"));
        assert_eq!(prompt["granted"], false);
        assert_eq!(
            call(run(&prompt, "always"))["content"],
            "v1 · Sample README for the selected application."
        );
        let pid = self.core.plugins.snapshot().runtime.pid.unwrap();
        let toggle = |enabled: bool| json!({"action":"enable","id":id,"enabled":enabled});
        call(refresh());
        let next = call(snapshot());
        assert_eq!(next["market"]["sequence"], 2);
        let preview = call(review(id, &self.fixture["two"], "v2"));
        assert_eq!(preview["package"]["manifest"]["api"], 2);
        assert!(preview["changes"]
            .as_array()
            .unwrap()
            .contains(&json!("api")));
        assert_eq!(
            call(snapshot())["plugins"][id]["package"]["digest"],
            self.fixture["one"]
        );
        call(install(&preview));
        let p = call(ask("upgrade"));
        assert_eq!(p["granted"], false);
        assert_eq!(
            call(run(&p, "once"))["content"],
            "v2 · Sample README for the selected application."
        );
        call(toggle(false));
        assert_eq!(call(snapshot())["plugins"][id]["enabled"], false);
        call(toggle(true));
        call(json!({"action":"rollback","id":id}));
        let restored = call(snapshot());
        assert_eq!(
            restored["plugins"][id]["package"]["digest"],
            self.fixture["one"]
        );
        assert_eq!(restored["plugins"][id]["grants"], json!([]));

        call(refresh());
        let delisted = call(snapshot());
        assert_eq!(
            delisted["market"]["installed"][id],
            json!({"reason":"delisted","blocked":false})
        );
        assert!(delisted["discovery"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["package"]["manifest"]["id"] != *id));
        let p = call(ask("withdrawn"));
        assert_eq!(
            call(run(&p, "always"))["content"],
            "v1 · Sample README for the selected application."
        );
        call(refresh());
        let revoked = call(snapshot());
        assert_eq!(revoked["plugins"][id]["enabled"], false);
        assert_eq!(revoked["plugins"][id]["grants"], json!([]));
        assert_eq!(
            revoked["market"]["installed"][id],
            json!({"reason":"revoked","blocked":true})
        );
        call(remove(id));

        seed_catalog(&self.core, "build/one");
        for key in ["selection", "licenses"] {
            let data = &self.fixture[key];
            let id = data["id"].as_str().unwrap();
            let preview = call(review(id, &data["digest"], key));
            assert_eq!(preview["package"]["digest"], data["digest"]);
            call(install(&preview));
            let p = call(
                json!({"action":"select","command":data["command"],"id":id,"current":"sample/one",
                "items":["sample/one","sample/two"],"request":format!("run-{key}"),"locale":"zh-CN"}),
            );
            assert_eq!(p["granted"], false);
            let reply = call(run(&p, "once"));
            if key == "selection" {
                assert_eq!(reply["rows"][0]["name"], "甲");
                assert_eq!(reply["rows"][1]["cells"]["license"], "MPL-2.0");
            } else {
                assert!(reply["content"].as_str().unwrap().contains("MIT"));
            }
            call(remove(id));
        }
        assert_eq!(self.core.plugins.snapshot().runtime.pid, Some(pid));
        assert_eq!(call(snapshot())["plugins"], json!({}));
        println!(
            "Signed test market {} · {id} · 4 sequences · 4 downloads · 5 runs · shared PID {pid}",
            self.core.channel.as_str()
        );
    }
}
