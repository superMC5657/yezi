use super::*;
use winreg::{transaction::Transaction, HKCR, HKCU};

const USER_KEY: &str = r"Software\Classes\yezi";
const COMMAND: &str = r"shell\open\command";

struct WindowsRegistry;

// 只有确实不存在才可补写。权限错误、错误的注册表类型等必须传给调用方。
fn optional<T>(value: io::Result<T>) -> io::Result<Option<T>> {
    match value {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

impl Registry for WindowsRegistry {
    fn command(&self, user_only: bool) -> io::Result<Option<String>> {
        let key = if user_only {
            HKCU.open_subkey(USER_KEY)
        } else {
            HKCR.open_subkey("yezi")
        };
        optional(
            key.and_then(|k| k.open_subkey(COMMAND))
                .and_then(|k| k.get_value("")),
        )
    }

    fn has_marker(&self) -> io::Result<bool> {
        Ok(optional(
            HKCR.open_subkey("yezi")
                .and_then(|k| k.get_value::<String, _>("URL Protocol")),
        )?
        .is_some())
    }

    fn installed(&self, channel: ReleaseChannel) -> io::Result<Option<PathBuf>> {
        // 两个 NSIS 模板都记录实际安装位置和文件名，支持自选目录与 Tauri → GPUI 升级。
        let key = format!(
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}",
            channel.product_name()
        );
        let Some(entry) = optional(HKCU.open_subkey(key))? else {
            return Ok(None);
        };
        let Some(name) = optional(entry.get_value::<String, _>("MainBinaryName"))? else {
            return Ok(None);
        };
        let folder: String = entry.get_value("InstallLocation")?;
        let folder = strip_verbatim_drive_str(folder.trim_matches('"'));
        if binary_channel(&name) != Some(channel)
            || !Path::new(folder).is_absolute()
            || is_windows_network_path(folder)
            || folder.contains('"')
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Some(Path::new(folder).join(name)))
    }

    fn apply(&self, change: Change) -> io::Result<()> {
        if change == Change::Remove {
            return HKCU.delete_subkey_all(USER_KEY);
        }
        let tx = Transaction::new()?;
        let (key, _) = HKCU.create_subkey_transacted(USER_KEY, &tx)?;
        key.set_value("URL Protocol", &"")?;
        if let Change::Assign(path) = change {
            let path = path.to_str().ok_or(io::ErrorKind::InvalidData)?;
            key.set_value("", &"URL:YeZi Protocol")?;
            let (icon, _) = key.create_subkey_transacted("DefaultIcon", &tx)?;
            icon.set_value("", &format!(r#""{path}",0"#))?;
            let (command, _) = key.create_subkey_transacted(COMMAND, &tx)?;
            command.set_value("", &format!(r#""{path}" "%1""#))?;
        }
        tx.commit()
    }
}

pub(in crate::deeplink) fn sync(
    channel: ReleaseChannel,
    action: ProtocolAction,
) -> io::Result<bool> {
    let lock_dir = crate::installer::coordination::default_lock_directory();
    let exe = yezi_model::path_utils::strip_verbatim_drive(std::env::current_exe()?);
    reconcile(&lock_dir, &WindowsRegistry, channel, &exe, action)
}
