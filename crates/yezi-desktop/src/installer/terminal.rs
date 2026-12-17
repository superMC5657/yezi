//! Interactive launch and opt-in command exposure. No shell profile edits.
use crate::AppResult;
use std::path::{Path, PathBuf};
use std::process::Command;
use yezi_model::models::InstalledApp;

fn working_dir(home: Option<PathBuf>, requested: Option<String>) -> AppResult<PathBuf> {
    let path = requested
        .map(PathBuf::from)
        .or(home)
        .ok_or("无法定位用户目录，请选择工作目录")?;
    if !path.is_absolute() || !path.is_dir() || path.read_dir().is_err() {
        return Err("工作目录不可访问，请重新选择".into());
    }
    Ok(path)
}

pub(super) fn launch(app: &InstalledApp, work_dir: Option<String>) -> AppResult<()> {
    let cwd = working_dir(super::paths::user_home_dir(), work_dir)?;
    if yezi_scanner::NodePm::from_method(&app.install_method).is_some() {
        return Ok(super::node_pm::launch_managed_cli_in(app, &cwd)?);
    }
    let target = Path::new(yezi_scanner::version::unquote_path(&app.install_path));
    if !target.is_absolute() || !target.is_file() {
        return Err("未找到已核实的程序入口，请重新扫描".into());
    }
    terminal_command(target, &cwd)?
        .spawn()
        .map_err(|e| format!("终端启动失败，请检查终端和工作目录: {e}"))?;
    Ok(())
}

#[cfg(windows)]
fn terminal_command(target: &Path, cwd: &Path) -> AppResult<Command> {
    use std::os::windows::process::CommandExt;
    if !target
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return Err("请指定已验证的 EXE 程序".into());
    }
    let mut command = Command::new(target);
    // A new Win32 console does not require cmd.exe or its command parser.
    command.current_dir(cwd).creation_flags(0x0000_0010);
    Ok(command)
}

#[cfg(target_os = "macos")]
fn terminal_command(target: &Path, cwd: &Path) -> AppResult<Command> {
    let mut command = Command::new("/usr/bin/osascript");
    command
        .arg("-e")
        .arg(
            r#"on run argv
set workDir to quoted form of item 1 of argv
set tool to quoted form of item 2 of argv
tell application "Terminal" to do script ("cd -- " & workDir & " && " & tool)
end run"#,
        )
        .arg(cwd)
        .arg(target);
    Ok(command)
}

#[cfg(target_os = "linux")]
fn terminal_command(target: &Path, cwd: &Path) -> AppResult<Command> {
    linux_terminal(target, cwd, |bin| bin.is_file())
}

#[cfg(target_os = "linux")]
fn linux_terminal(
    target: &Path,
    cwd: &Path,
    available: impl Fn(&Path) -> bool,
) -> AppResult<Command> {
    // Fixed absolute emulator paths. No PATH search in the selected project.
    let choices: &[(&str, &[&str])] = &[
        ("/usr/bin/gnome-terminal", &["--"]),
        ("/usr/bin/konsole", &["-e"]),
        ("/usr/bin/xfce4-terminal", &["-x"]),
        ("/usr/bin/alacritty", &["-e"]),
        ("/usr/bin/kitty", &[]),
        ("/usr/bin/wezterm", &["start", "--"]),
        ("/usr/bin/xterm", &["-e"]),
        ("/usr/bin/x-terminal-emulator", &["-e"]),
    ];
    let (program, args) = choices
        .iter()
        .find(|(p, _)| available(Path::new(p)))
        .ok_or("未找到可用终端，请安装 gnome-terminal、konsole 或 xterm")?;
    let mut command = Command::new(program);
    command
        .current_dir(cwd)
        .args(*args)
        .args(["/usr/bin/env", "--"])
        .arg(target);
    Ok(command)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn terminal_command(_target: &Path, _cwd: &Path) -> AppResult<Command> {
    Err("当前系统暂不支持终端启动".into())
}

use super::InstallerHost;

// Restart/retry classification may change metadata only. Never create, move,
// delete, or adopt an unproven command entry as part of reconciliation.
pub(super) fn reconcile(_state: &dyn InstallerHost) -> AppResult<()> {
    #[cfg(unix)]
    {
        let Some(home) = std::env::home_dir() else {
            return Ok(());
        };
        commands::Environment { home, dirs: vec![] }.reconcile(_state, None)?;
    }
    #[cfg(windows)]
    super::windows_path::reconcile(_state)?;
    Ok(())
}
#[cfg(unix)]
use yezi_db::lifecycle::Installation;

#[cfg(unix)]
pub(super) fn preview(
    state: &dyn InstallerHost,
    instance: &Installation,
    path: &Path,
    remove: bool,
) -> AppResult<(String, String, String)> {
    let env = commands::Environment::current()?;
    let guard = commands::lock(state)?;
    env.reconcile_locked(state, Some(&instance.installation_id))?;
    let plan = env.plan(state, instance, path, remove)?;
    let proof = plan.proof(&env, instance, remove, &guard)?;
    let action = if remove {
        "撤销此命令入口，不删除程序"
    } else if plan.registered.is_some() {
        "已绑定此命令，无需重复创建"
    } else {
        "创建此命令的符号链接"
    };
    let priority = if plan.priority == 0 {
        "目录已不在 PATH 中".to_string()
    } else {
        format!("PATH 第 {} 项", plan.priority)
    };
    Ok((
        plan.entry.display().to_string(),
        format!(
            "{action} → {}。{priority}。不改 Shell 配置；若未生效请重开终端。",
            path.display()
        ),
        proof,
    ))
}
#[cfg(unix)]
pub(super) fn apply(
    state: &dyn InstallerHost,
    instance: &Installation,
    path: &Path,
    remove: bool,
    proof: &str,
) -> AppResult<()> {
    commands::Environment::current()?.commit(state, instance, path, remove, proof)
}

#[cfg(unix)]
mod commands {
    use super::*;
    use crate::installer::coordination::InstallLockGuard;
    use rusqlite::params;
    use rustix::fs::{self as at, AtFlags, Mode, OFlags};
    use serde::{Deserialize, Serialize};
    use sha2::{Digest, Sha256};
    use std::fs::{self, File};
    use std::os::unix::fs::MetadataExt;

    pub(super) struct Environment {
        pub(super) home: PathBuf,
        pub(super) dirs: Vec<PathBuf>,
    }

    pub(super) fn lock(state: &dyn InstallerHost) -> AppResult<InstallLockGuard> {
        Ok(state
            .install_locks()
            .try_acquire("!yezi-user-commands-v1!")?)
    }

    pub(super) struct Plan {
        pub(super) entry: PathBuf,
        pub(super) priority: usize,
        pub(super) registered: Option<String>,
        target: PathBuf,
        dir: File,
    }

    #[derive(Serialize, Deserialize)]
    struct Pending {
        previous: Option<String>,
        device: u64,
        inode: u64,
    }

    fn review_message(entry: &Path) -> String {
        format!(
            "命令入口待核对：{}。YeZi 不会接管或删除无法验证的入口。请检查确切路径；若不再需要此入口，请自行移走它（保留程序文件），再重新预览撤销 PATH 或重开 YeZi。仍可按完整路径启动。",
            entry.display()
        )
    }

    fn uid() -> u32 {
        rustix::process::geteuid().as_raw()
    }

    fn directory(home: &Path, dir: &Path) -> AppResult<File> {
        if !home.is_absolute() || dir.canonicalize()? != dir || !dir.starts_with(home) {
            return Err("用户命令目录不可使用别名".into());
        }
        for parent in dir.ancestors().take_while(|p| p.starts_with(home)) {
            let m = parent.symlink_metadata()?;
            if !m.is_dir() || m.uid() != uid() || m.mode() & 0o022 != 0 {
                return Err("用户命令目录归属或权限不安全".into());
            }
        }
        let fd = File::from(
            at::open(
                dir,
                OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(std::io::Error::from)?,
        );
        let m = fd.metadata()?;
        if m.uid() != uid() || m.mode() & 0o722 != 0o700 {
            return Err("请为用户命令目录设置安全的读写权限".into());
        }
        Ok(fd)
    }

    impl Environment {
        pub(super) fn current() -> AppResult<Self> {
            let home = std::env::home_dir().ok_or("请手动设置用户 PATH")?;
            let raw = std::env::var_os("PATH").ok_or("请手动配置 PATH")?;
            Ok(Self {
                home,
                dirs: std::env::split_paths(&raw).collect(),
            })
        }

        pub(super) fn reconcile(
            &self,
            state: &dyn InstallerHost,
            installation_id: Option<&str>,
        ) -> AppResult<()> {
            let _guard = lock(state)?;
            self.reconcile_locked(state, installation_id)
        }

        pub(super) fn reconcile_locked(
            &self,
            state: &dyn InstallerHost,
            installation_id: Option<&str>,
        ) -> AppResult<()> {
            let mut warnings = Vec::new();
            let db = state.db()?;
            let rows = {
                let mut query = db.conn().prepare(
                    "SELECT installation_id,entry,target,proof FROM cli_paths
                     WHERE (proof LIKE 'pending:%' AND (?1 IS NULL OR installation_id=?1))
                        OR NOT EXISTS (SELECT 1 FROM installation_instances i
                                       WHERE i.installation_id=cli_paths.installation_id)",
                )?;
                let rows = query.query_map([installation_id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            for (id, entry, target, intent) in rows {
                let pending = intent.starts_with("pending:");
                let observation = self.observe(Path::new(&entry), Path::new(&target), &intent);
                if !pending && !matches!(observation, Ok(None)) {
                    // A forgotten app may still have a confirmed and visible
                    // command. Keep its proof until the user moves the entry.
                    continue;
                }
                match observation {
                    Ok(update) => db.durable(|| {
                        let changed = match update {
                            Some(ref proof) => db.exec_write(
                                "UPDATE cli_paths SET proof=?5 WHERE installation_id=?1
                                 AND entry=?2 AND target=?3 AND proof=?4",
                                params![id, entry, target, intent, proof],
                            )?,
                            None => db.exec_write(
                                "DELETE FROM cli_paths WHERE installation_id=?1
                                 AND entry=?2 AND target=?3 AND proof=?4 AND
                                 (?5 OR NOT EXISTS (SELECT 1 FROM installation_instances i
                                                   WHERE i.installation_id=cli_paths.installation_id))",
                                params![id, entry, target, intent, pending],
                            )?,
                        };
                        if changed == 1 { Ok(()) } else { Err(rusqlite::Error::QueryReturnedNoRows) }
                    })?,
                    Err(e) if installation_id.is_none_or(|selected| selected == id) => {
                        warnings.push(e.to_string());
                    }
                    Err(_) => (),
                }
            }
            if warnings.is_empty() {
                Ok(())
            } else {
                Err(warnings.join("\n").into())
            }
        }

        // An exact pre-effect identity permits retaining the old registration
        // after an interrupted withdrawal. A missing entry permits clearing the
        // registration. A matching link target alone never proves ownership.
        fn observe(&self, entry: &Path, target: &Path, raw: &str) -> AppResult<Option<String>> {
            let manual = || review_message(entry);
            let parent = entry.parent().ok_or_else(manual)?;
            let valid_name = entry.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                crate::installer::single_file::safe_component(n) && !n.starts_with(['.', '-', ' '])
            });
            if !valid_name
                || !target.is_absolute()
                || target.file_name() != entry.file_name()
                || ![self.home.join(".local/bin"), self.home.join("bin")]
                    .contains(&parent.to_owned())
            {
                return Err(manual().into());
            }
            let dir = directory(&self.home, parent)
                .map_err(|_| format!("{} 请先恢复可安全访问的原命令目录。", manual()))?;
            let metadata = dir.metadata()?;
            let intent = raw
                .strip_prefix("pending:")
                .and_then(|text| serde_json::from_str::<Pending>(text).ok());
            match at::statat(
                &dir,
                entry.file_name().ok_or_else(manual)?,
                AtFlags::SYMLINK_NOFOLLOW,
            ) {
                Err(rustix::io::Errno::NOENT) => {
                    // Do not mistake a concurrently replaced directory for the
                    // one whose command namespace we just inspected.
                    let now = parent.symlink_metadata()?;
                    if now.is_dir() && now.dev() == metadata.dev() && now.ino() == metadata.ino() {
                        Ok(None)
                    } else {
                        Err(manual().into())
                    }
                }
                Ok(_) => {
                    let saved = intent
                        .filter(|i| i.device == metadata.dev() && i.inode == metadata.ino())
                        .and_then(|i| i.previous)
                        .ok_or_else(manual)?;
                    let plan = Plan {
                        entry: entry.to_owned(),
                        target: target.to_owned(),
                        priority: 0,
                        dir,
                        registered: None,
                    };
                    if plan.link_stamp().ok().as_ref() == Some(&saved) {
                        Ok(Some(saved))
                    } else {
                        Err(manual().into())
                    }
                }
                Err(_) => Err(manual().into()),
            }
        }

        pub(super) fn plan(
            &self,
            state: &dyn InstallerHost,
            instance: &Installation,
            path: &Path,
            remove: bool,
        ) -> AppResult<Plan> {
            if !path.is_absolute() || (!remove && !path.symlink_metadata()?.is_file()) {
                return Err("程序位置已更改".into());
            }
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| {
                    crate::installer::single_file::safe_component(s)
                        && !s.starts_with(['.', '-', ' '])
                })
                .ok_or("请使用安全的命令文件名")?;
            let id = &instance.installation_id;
            let saved: Option<String> = state
                .db()?
                .query_scalar_opt("SELECT entry FROM cli_paths WHERE installation_id=?1", [id])?;
            if remove && saved.is_none() {
                return Err("没有由此安装创建的命令入口".into());
            }
            // Withdrawal only targets the recorded link. A different PATH order or
            // additional command cannot authorize removal of another entry.
            let mut chosen = None;
            let mut unavailable = Vec::new();
            if remove {
                let saved_path = Path::new(saved.as_deref().ok_or("不存在原始入口")?);
                let parent = saved_path.parent().ok_or("未找到命令目录")?;
                if ![self.home.join(".local/bin"), self.home.join("bin")]
                    .contains(&parent.to_owned())
                    || saved_path != parent.join(name)
                {
                    return Err("命令目录不匹配，请手动核对".into());
                }
                let priority = self
                    .dirs
                    .iter()
                    .position(|p| p == parent)
                    .map_or(0, |i| i + 1);
                chosen = Some((
                    priority,
                    saved_path.to_owned(),
                    directory(&self.home, parent)?,
                ));
            }
            let mut budget = 50000usize;
            let folded = name.to_lowercase();
            for (i, dir) in self.dirs.iter().enumerate().filter(|_| !remove) {
                if !dir.is_absolute() {
                    return Err("PATH 含相对或空目录，请手动检查".into());
                }
                if !dir.try_exists()? {
                    continue;
                }
                if dir == &self.home.join(".local/bin") || dir == &self.home.join("bin") {
                    let path = dir.join(name);
                    if chosen.is_none() && saved.as_ref().is_none_or(|s| Path::new(s) == path) {
                        match directory(&self.home, dir) {
                            Ok(directory) => chosen = Some((i + 1, path, directory)),
                            Err(err) => unavailable.push(format!("{}：{err}", dir.display())),
                        }
                    }
                }
                for file in fs::read_dir(dir)? {
                    budget = budget.checked_sub(1).ok_or("PATH 目录过大，请手动核对")?;
                    let file = file?;
                    if file.file_name().to_string_lossy().to_lowercase() != folded {
                        continue;
                    }
                    let hit = file.path();
                    if hit == path {
                        return Err(format!(
                            "命令已在 PATH 第 {} 项：{}，无需添加",
                            i + 1,
                            path.display()
                        )
                        .into());
                    }
                    if saved.as_ref().is_none_or(|s| Path::new(s) != hit) {
                        return Err(format!(
                            "PATH 第 {} 项有同名命令 {}，请更名后重试或手动配置",
                            i + 1,
                            hit.display()
                        )
                        .into());
                    }
                }
            }
            let (priority,entry,dir)=chosen.ok_or_else(|| {
                let remedy="请将自己独占、可写的 ~/.local/bin 或 ~/bin 添加到 PATH，重开 YeZi 后重试；程序仍可按完整路径启动";
                if unavailable.is_empty() { remedy.to_owned() } else { format!("{}。{remedy}",unavailable.join("；")) }
            })?;
            let mut plan = Plan {
                entry,
                priority,
                dir,
                target: path.to_owned(),
                registered: None,
            };
            if let Some(entry) = saved {
                let stored:Option<String>=state.db()?.query_scalar_opt(
                    "SELECT proof FROM cli_paths WHERE installation_id=?1 AND entry=?2 AND target=?3",
                    params![id,entry,path.to_str().ok_or("无法表示程序路径")?],
                )?;
                if stored.as_deref() != Some(&plan.link_stamp()?) {
                    return Err("命令入口已变化或待核对，请手动检查".into());
                }
                plan.registered = stored;
            }
            Ok(plan)
        }

        pub(super) fn commit(
            &self,
            state: &dyn InstallerHost,
            instance: &Installation,
            path: &Path,
            remove: bool,
            expected: &str,
        ) -> AppResult<()> {
            let guard = lock(state)?;
            let plan = self.plan(state, instance, path, remove)?;
            if plan.proof(self, instance, remove, &guard)? != expected {
                return Err("命令或 PATH 已变化，请重新预览".into());
            }
            if !remove && plan.registered.is_some() {
                return Ok(());
            }
            guard.invalidate()?;
            let id = &instance.installation_id;
            let entry = plan.entry.to_str().ok_or("命令路径无效")?;
            let target = path.to_str().ok_or("程序路径无效")?;
            let metadata = plan.dir.metadata()?;
            let intent = format!(
                "pending:{}",
                serde_json::to_string(&Pending {
                    previous: plan.registered.clone(),
                    device: metadata.dev(),
                    inode: metadata.ino(),
                })?
            );
            {
                let db = state.db()?;
                db.durable(|| {
                    let n=if remove {
                        db.exec_write(
                            "UPDATE cli_paths SET proof=?1 WHERE installation_id=?2 AND entry=?3 AND target=?4 AND proof=?5",
                            params![intent,id,entry,target,plan.registered],
                        )?
                    }else{
                        db.exec_write(
                            "INSERT INTO cli_paths(installation_id,entry,target,proof) VALUES(?1,?2,?3,?4)",
                            params![id,entry,target,intent],
                        )?
                    };
                    if n!=1{return Err(rusqlite::Error::QueryReturnedNoRows);}
                    Ok(())
                })?;
            }
            let effect = if remove {
                plan.withdraw()
            } else {
                at::symlinkat(path, &plan.dir, plan.name())
                    .map_err(|e| std::io::Error::from(e).into())
            };
            if let Err(e) = effect {
                // A withdrawal may have staged the link before failing. Retry
                // by inspecting the visible entry, not by guessing rollback.
                return Err(format!("{e}。{}", review_message(&plan.entry)).into());
            }
            let finish = || -> AppResult<()> {
                plan.dir.sync_all()?;
                let stamp = if remove {
                    None
                } else {
                    Some(plan.link_stamp()?)
                };
                let db = state.db()?;
                db.durable(|| {
                    let n = if let Some(stamp) = stamp {
                        db.exec_write(
                            "UPDATE cli_paths SET proof=?1 WHERE installation_id=?2 AND proof=?3",
                            params![stamp, id, intent],
                        )?
                    } else {
                        db.exec_write(
                            "DELETE FROM cli_paths WHERE installation_id=?1 AND proof=?2",
                            params![id, intent],
                        )?
                    };
                    if n != 1 {
                        return Err(rusqlite::Error::QueryReturnedNoRows);
                    }
                    Ok(())
                })?;
                Ok(())
            };
            finish().map_err(|e| format!("命令入口已变更，登记待核对：{entry}：{e}").into())
        }
    }

    impl Plan {
        fn name(&self) -> &std::ffi::OsStr {
            self.entry.file_name().expect("validated command name")
        }

        pub(super) fn proof(
            &self,
            env: &Environment,
            instance: &Installation,
            remove: bool,
            guard: &InstallLockGuard,
        ) -> AppResult<String> {
            let m = self.dir.metadata()?;
            let payload = serde_json::to_vec(&(
                &env.dirs,
                &instance.installation_id,
                instance.generation,
                remove,
                &self.target,
                &self.entry,
                m.dev(),
                m.ino(),
                &self.registered,
                guard.revision()?,
            ))?;
            Ok(hex::encode(Sha256::digest(payload)))
        }

        fn link_stamp(&self) -> AppResult<String> {
            let m = self.entry.symlink_metadata()?;
            let s = at::statat(&self.dir, self.name(), AtFlags::SYMLINK_NOFOLLOW)
                .map_err(std::io::Error::from)?;
            if !m.is_symlink()
                || m.uid() != uid()
                || m.nlink() != 1
                || u128::from(m.dev()) != s.st_dev as u128
                || m.ino() != s.st_ino
                || self.entry.read_link()? != self.target
            {
                return Err("入口并非原有的专用符号链接".into());
            }
            Ok(format!(
                "{}:{}:{}:{}",
                m.dev(),
                m.ino(),
                m.ctime(),
                m.ctime_nsec()
            ))
        }

        #[cfg(any(target_os = "linux", target_os = "macos"))]
        fn withdraw(&self) -> AppResult<()> {
            if self.registered.as_deref() != Some(&self.link_stamp()?) {
                return Err("入口已变化".into());
            }
            let before = self.entry.symlink_metadata()?;
            let temp = format!(".yezi-withdraw-{}", crate::installer::review::random_id()?);
            let move_entry = |from: &std::ffi::OsStr, to: &std::ffi::OsStr| {
                at::renameat_with(&self.dir, from, &self.dir, to, at::RenameFlags::NOREPLACE)
            };
            move_entry(self.name(), temp.as_ref()).map_err(std::io::Error::from)?;
            let staged = self.entry.with_file_name(&temp);
            // No-replace move first: a concurrent substitution is returned, not unlinked.
            if !staged
                .symlink_metadata()
                .is_ok_and(|m| m.is_symlink() && m.dev() == before.dev() && m.ino() == before.ino())
                || staged.read_link().ok().as_ref() != Some(&self.target)
            {
                move_entry(temp.as_ref(), self.name())
                    .map_err(|_| format!("入口发生变化，请手动核对 {}", staged.display()))?;
                return Err("入口发生变化，已停止".into());
            }
            at::unlinkat(&self.dir, temp.as_str(), AtFlags::empty())
                .map_err(|e| format!("入口已暂存，请核对 {}：{e}", staged.display()))?;
            Ok(())
        }

        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        fn withdraw(&self) -> AppResult<()> {
            Err("当前系统不支持安全撤销，请手动检查".into())
        }
    }
}
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[test]
    fn interactive_terminal_uses_literal_argv_and_selected_workdir() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("测试 repo & $tag; 'literal'");
        std::fs::create_dir(&repo).unwrap();
        let cwd = working_dir(None, Some(repo.display().to_string())).unwrap();
        let target = repo.join("Herdr/程序 $argv; 'test'");
        let command =
            linux_terminal(&target, &cwd, |bin| bin == Path::new("/usr/bin/xterm")).unwrap();
        assert_eq!(command.get_current_dir(), Some(repo.as_path()));
        assert_eq!(command.get_program(), "/usr/bin/xterm");
        assert_eq!(
            command
                .get_args()
                .map(|a| a.to_str().unwrap())
                .collect::<Vec<_>>(),
            vec!["-e", "/usr/bin/env", "--", target.to_str().unwrap()]
        );
        assert!(linux_terminal(&target, &repo, |_| false).is_err());
        assert!(working_dir(Some(repo), Some("missing".into())).is_err());
    }
    #[test]
    fn interrupted_links_are_reconciled_without_touching_the_filesystem() {
        use crate::installer::TestInstallerHost;
        use rusqlite::params;
        use std::{fs, os::unix::fs::MetadataExt};
        let temp = tempfile::tempdir().unwrap();
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let home = temp.path().canonicalize().unwrap();
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
        let bin = home.join("bin");
        fs::DirBuilder::new().mode(0o700).create(&bin).unwrap();
        let target = home.join("app");
        fs::write(&target, b"program").unwrap();
        let entry = bin.join("app");
        let env = commands::Environment {
            home: home.clone(),
            dirs: vec![bin.clone()],
        };
        let host = TestInstallerHost::new(yezi_db::Database::open(home.join("db")).unwrap());
        let previous = || {
            let m = entry.symlink_metadata().unwrap();
            format!("{}:{}:{}:{}", m.dev(), m.ino(), m.ctime(), m.ctime_nsec())
        };
        let put = |proof: &str| {
            host.db().unwrap().exec_write(
            "INSERT OR REPLACE INTO cli_paths(installation_id,entry,target,proof) VALUES('orphan',?1,?2,?3)",
            params![entry.to_str().unwrap(), target.to_str().unwrap(), proof],
        ).unwrap()
        };
        let proof = || -> Option<String> {
            host.db()
                .unwrap()
                .query_scalar_opt(
                    "SELECT proof FROM cli_paths WHERE installation_id='orphan'",
                    [],
                )
                .unwrap()
        };
        let dir = bin.metadata().unwrap();
        let intent = |prior: Option<String>| {
            format!(
                "pending:{}",
                serde_json::json!({
                    "previous": prior, "device": dir.dev(), "inode": dir.ino(),
                })
            )
        };

        // Legacy and current interrupted additions with no observed effect.
        for pending in ["pending:legacy".to_owned(), intent(None)] {
            put(&pending);
            env.reconcile(&host, None).unwrap();
            assert!(proof().is_none());
            assert!(entry.symlink_metadata().is_err());
        }
        // An unproven link with the expected target still isn't ours.
        std::os::unix::fs::symlink(&target, &entry).unwrap();
        put(&intent(None));
        assert!(env.reconcile(&host, None).is_err());
        assert_eq!(entry.read_link().unwrap(), target);
        assert_eq!(proof(), Some(intent(None)));
        fs::rename(&entry, bin.join("manually-saved")).unwrap();
        env.reconcile(&host, Some("orphan")).unwrap();
        assert!(proof().is_none());

        // A withdrawal interrupted before the first mutation restores the
        // authenticated registration; completion only retires the metadata.
        std::os::unix::fs::symlink(&target, &entry).unwrap();
        let stamp = previous();
        put(&intent(Some(stamp.clone())));
        env.reconcile(&host, None).unwrap();
        assert_eq!(proof(), Some(stamp.clone()));
        assert_eq!(entry.read_link().unwrap(), target);
        env.reconcile(&host, None).unwrap();
        assert_eq!(proof(), Some(stamp.clone()));
        // An active orphan is retired only after the user removes the entry.
        fs::remove_file(&entry).unwrap();
        env.reconcile(&host, None).unwrap();
        assert!(proof().is_none());
        put(&intent(Some(stamp)));
        env.reconcile(&host, None).unwrap();
        assert!(proof().is_none());
        assert_eq!(fs::read(&target).unwrap(), b"program");
        assert_eq!(bin.join("manually-saved").read_link().unwrap(), target);
    }

    #[test]
    fn natural_umask_path_selection_uses_only_an_existing_private_target() {
        use crate::installer::TestInstallerHost;
        use std::{
            fs,
            os::unix::fs::{DirBuilderExt, PermissionsExt},
            process::Command,
        };
        const CHILD: &str = "YEZI_TEST_NATURAL_UMASK_CHILD";
        let Ok(mask) = std::env::var(CHILD) else {
            for mask in ["002", "022"] {
                let status=Command::new("/bin/sh").args(["-c","umask \"$1\"; exec \"$2\" --exact \"$3\"","test",mask])
                    .arg(std::env::current_exe().unwrap())
                    .arg("installer::terminal::tests::natural_umask_path_selection_uses_only_an_existing_private_target")
                    .env(CHILD,mask).status().unwrap();
                assert!(status.success());
            }
            return;
        };
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
        let first = home.join(".local/bin");
        let safe = home.join("bin");
        fs::create_dir_all(&first).unwrap();
        fs::DirBuilder::new().mode(0o700).create(&safe).unwrap();
        let scope = commands::Environment {
            home: home.clone(),
            dirs: vec![first.clone(), safe.clone()],
        };
        let host = TestInstallerHost::new(yezi_db::Database::open(home.join("db")).unwrap());
        let instance = Installation {
            installation_id: "owned-test".into(),
            generation: 1,
            preview_epoch: 0,
            layout: "single".into(),
            ownership: "self".into(),
            file_proof: None,
            removal_grant: None,
        };
        let path = home.join("hello");
        fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let before = first.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(before, if mask == "002" { 0o775 } else { 0o755 });
        if mask == "002" {
            let unusable = commands::Environment {
                home: home.clone(),
                dirs: vec![first.clone()],
            };
            let error = match unusable.plan(&host, &instance, &path, false) {
                Err(error) => error.to_string(),
                Ok(_) => panic!("the only directory was group-writable"),
            };
            assert!(error.contains(&first.to_string_lossy()[..]));
            assert!(error.contains("归属或权限不安全") || error.contains("安全的读写权限"));
            assert!(error.contains("完整路径启动"));
            assert!(!first.join("hello").exists());
            assert_eq!(
                first.metadata().unwrap().permissions().mode() & 0o777,
                before
            );
        }
        let entry = if mask == "002" { &safe } else { &first };
        for remove in [false, true] {
            let proof = {
                let lock = commands::lock(&host).unwrap();
                scope
                    .plan(&host, &instance, &path, remove)
                    .unwrap()
                    .proof(&scope, &instance, remove, &lock)
                    .unwrap()
            };
            scope
                .commit(&host, &instance, &path, remove, &proof)
                .unwrap();
            if !remove {
                assert!(Command::new(entry.join("hello"))
                    .status()
                    .unwrap()
                    .success());
            }
        }
        assert!(!entry.join("hello").exists());
        assert_eq!(
            first.metadata().unwrap().permissions().mode() & 0o777,
            before
        );
    }

    #[test]
    fn unsafe_command_home_ancestor_link_and_collision_are_read_only() {
        use crate::installer::TestInstallerHost;
        use std::{
            fs,
            os::unix::fs::{symlink, PermissionsExt},
        };
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap().join("home");
        let parent = home.join(".local");
        let bin = parent.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let mode = |path: &Path| fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777;
        let set = |path: &Path, bits| {
            fs::set_permissions(path, fs::Permissions::from_mode(bits)).unwrap()
        };
        let host = TestInstallerHost::new(yezi_db::Database::open(temp.path().join("db")).unwrap());
        let instance = Installation {
            installation_id: "isolated-dir-check".into(),
            generation: 1,
            preview_epoch: 0,
            layout: "single".into(),
            ownership: "self".into(),
            file_proof: None,
            removal_grant: None,
        };
        let source = temp.path().join("sampletool");
        fs::write(&source, b"fixture").unwrap();
        set(&source, 0o700);
        let env = commands::Environment {
            home: home.clone(),
            dirs: vec![bin.clone()],
        };
        for (home_mode, parent_mode) in [(0o775, 0o755), (0o755, 0o775)] {
            set(&home, home_mode);
            set(&parent, parent_mode);
            set(&bin, 0o755);
            assert!(env.plan(&host, &instance, &source, false).is_err());
            assert_eq!(
                (mode(&home), mode(&parent), mode(&bin)),
                (home_mode, parent_mode, 0o755)
            );
            assert!(!bin.join("sampletool").exists());
        }
        set(&parent, 0o755);
        let original_dir = parent.join("original-bin");
        fs::rename(&bin, &original_dir).unwrap();
        symlink(&original_dir, &bin).unwrap();
        let link_mode = mode(&bin);
        assert!(env.plan(&host, &instance, &source, false).is_err());
        assert_eq!(mode(&bin), link_mode);
        assert_eq!(fs::read_link(&bin).unwrap(), original_dir);
        assert_eq!(mode(&original_dir), 0o755);
        assert!(!original_dir.join("sampletool").exists());

        fs::remove_file(&bin).unwrap();
        fs::rename(&original_dir, &bin).unwrap();
        let collision = bin.join("SampleTool");
        fs::write(&collision, b"another user's command").unwrap();
        set(&collision, 0o755);
        assert!(env.plan(&host, &instance, &source, false).is_err());
        assert_eq!(fs::read(&collision).unwrap(), b"another user's command");
        assert_eq!(mode(&collision), 0o755);
        assert_eq!(fs::read(&source).unwrap(), b"fixture");
        assert_eq!(mode(&source), 0o700);
        assert!(!bin.join("sampletool").exists());
    }

    #[test]
    fn two_commands_keep_user_files_and_reject_changed_path_or_link() {
        use crate::installer::TestInstallerHost;
        use std::fs;
        let temp = tempfile::tempdir().unwrap();
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let home = temp.path().canonicalize().unwrap();
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
        let bin = home.join(".local/bin");
        let second = home.join("other");
        let mut dirs = fs::DirBuilder::new();
        dirs.recursive(true).mode(0o700).create(&bin).unwrap();
        dirs.create(&second).unwrap();
        let host = TestInstallerHost::new(yezi_db::Database::open(home.join("db")).unwrap());
        let mut env = commands::Environment {
            home: home.clone(),
            dirs: vec![bin.clone(), second.clone()],
        };
        let prepare =
            |env: &commands::Environment, instance: &Installation, path: &Path, remove: bool| {
                let guard = commands::lock(&host)?;
                let plan = env.plan(&host, instance, path, remove)?;
                plan.proof(env, instance, remove, &guard)
            };
        let instance = |id: &str| Installation {
            installation_id: id.into(),
            generation: 1,
            preview_epoch: 0,
            layout: "single".into(),
            ownership: "self".into(),
            file_proof: None,
            removal_grant: None,
        };
        let a = instance("one");
        let b = instance("two");
        let first = home.join("jg");
        let other = home.join("herdr");
        fs::write(&first, b"original").unwrap();
        fs::write(&other, b"layout").unwrap();
        fs::write(bin.join("user"), b"user").unwrap();
        let guard = commands::lock(&host).unwrap();
        assert!(prepare(&env, &a, &first, false).is_err());
        drop(guard);
        let old = prepare(&env, &a, &first, false).unwrap();
        env.dirs.reverse();
        assert!(env.commit(&host, &a, &first, false, &old).is_err());
        assert!(!bin.join("jg").exists());
        for (id, path) in [(&a, &first), (&b, &other)] {
            let proof = prepare(&env, id, path, false).unwrap();
            env.commit(&host, id, path, false, &proof).unwrap();
        }
        fs::write(&first, b"upgraded").unwrap();
        let again = prepare(&env, &a, &first, false).unwrap();
        env.commit(&host, &a, &first, false, &again).unwrap();
        assert_eq!(fs::read(bin.join("jg")).unwrap(), b"upgraded");
        assert!(prepare(&env, &b, &first, true).is_err());
        let remove = prepare(&env, &a, &first, true).unwrap();
        env.commit(&host, &a, &first, true, &remove).unwrap();
        assert!(bin.join("jg").symlink_metadata().is_err());
        assert_eq!(fs::read(bin.join("herdr")).unwrap(), b"layout");
        assert_eq!(fs::read(bin.join("user")).unwrap(), b"user");
        let proof = prepare(&env, &b, &other, true).unwrap();
        fs::rename(bin.join("herdr"), home.join("old-link")).unwrap();
        fs::write(bin.join("herdr"), b"replacement").unwrap();
        assert!(env.commit(&host, &b, &other, true, &proof).is_err());
        assert_eq!(fs::read(bin.join("herdr")).unwrap(), b"replacement");
        fs::write(second.join("JG"), b"user").unwrap();
        assert!(prepare(&env, &a, &first, false).is_err());
        assert!(commands::Environment {
            home: home.clone(),
            dirs: vec![second]
        }
        .plan(&host, &a, &first, false)
        .is_err());
    }
}
