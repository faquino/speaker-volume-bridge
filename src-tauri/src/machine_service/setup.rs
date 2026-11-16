//! What a per-machine install prepares besides the service: the data folder's
//! permissions, the firewall rule and the switch that makes trays clients.
//! Runs elevated, so it never acts through anything a standard user could
//! have put in its way.
use super::paths::ServicePaths;
use std::{
    fs, io,
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
/// SYSTEM and administrators full control, the service account (LocalService)
/// modify, nobody else; inheritance from ProgramData is removed.
const DATA_GRANTS: [&str; 3] = [
    "*S-1-5-18:(OI)(CI)F",
    "*S-1-5-32-544:(OI)(CI)F",
    "*S-1-5-19:(OI)(CI)M",
];

/// Creates `%ProgramData%\<identifier>`, or takes over an existing one only if
/// it is a real folder owned by SYSTEM or the administrators. Anything else
/// there (a folder a standard user created first, a link) is moved aside.
pub fn prepare_data_folder(paths: &ServicePaths) -> io::Result<()> {
    let root = paths.root();
    match fs::symlink_metadata(root) {
        Ok(metadata)
            if metadata.is_dir()
                && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
                && owned_by_system(root)? => {}
        Ok(_) => set_aside(root)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    fs::create_dir_all(root)?;
    let mut arguments: Vec<String> = vec![
        root.display().to_string(),
        "/inheritance:r".into(),
        "/grant:r".into(),
    ];
    arguments.extend(DATA_GRANTS.iter().map(|grant| (*grant).to_owned()));
    arguments.extend(["/L".into(), "/Q".into()]);
    icacls(&arguments)?;
    // What is already inside (an earlier configuration, logs) takes the same
    // permissions from the folder.
    if fs::read_dir(root)?.next().is_some() {
        icacls(&[
            root.join("*").display().to_string(),
            "/reset".into(),
            "/T".into(),
            "/C".into(),
            "/L".into(),
            "/Q".into(),
        ])?;
    }
    Ok(())
}

fn set_aside(root: &Path) -> io::Result<()> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let mut aside = root.as_os_str().to_owned();
    aside.push(format!(".untrusted-{seconds}"));
    let aside = PathBuf::from(aside);
    // Renaming moves a link itself, never what it points to.
    fs::rename(root, &aside)?;
    println!(
        "{} was not created by this installer; moved it to {}.",
        root.display(),
        aside.display()
    );
    Ok(())
}

#[allow(unsafe_code)] // Owner lookup by path; the descriptor is freed here.
fn owned_by_system(path: &Path) -> io::Result<bool> {
    use windows::Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::{
            Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT},
            IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
            WinBuiltinAdministratorsSid, WinLocalSystemSid,
        },
    };
    let name = windows::core::HSTRING::from(path.as_os_str());
    let mut owner = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `name` outlives the call; both out-pointers are live locals; the
    // descriptor Windows allocates (which `owner` points into) is freed once,
    // after the last use of `owner`.
    unsafe {
        GetNamedSecurityInfoW(
            &name,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&raw mut owner),
            None,
            None,
            None,
            &raw mut descriptor,
        )
        .ok()
        .map_err(io::Error::other)?;
        let trusted = [WinBuiltinAdministratorsSid, WinLocalSystemSid]
            .into_iter()
            .any(|kind| IsWellKnownSid(owner, kind).as_bool());
        LocalFree(Some(HLOCAL(descriptor.0)));
        Ok(trusted)
    }
}

/// Speaker events arrive from the local network, on a port that changes each
/// session. Rules from earlier prompts go first: a Block rule would win.
pub fn allow_through_firewall(executable: &Path, product_name: &str) -> io::Result<()> {
    let program = format!("program=\"{}\"", executable.display());
    // Fails harmlessly when no rule matches.
    let _ = netsh(&["advfirewall firewall delete rule name=all", &program]);
    let name = format!("name=\"{}\"", rule_name(product_name));
    netsh(&[
        "advfirewall firewall add rule",
        &name,
        "dir=in action=allow",
        &program,
        "remoteip=localsubnet profile=private,domain enable=yes",
    ])
}

pub fn remove_firewall_rule(product_name: &str) {
    let name = format!("name=\"{}\"", rule_name(product_name));
    let _ = netsh(&["advfirewall firewall delete rule", &name]);
}

fn rule_name(product_name: &str) -> String {
    format!("{product_name} (service)")
}

fn system_tool(name: &str) -> PathBuf {
    // A 64-bit process sees the real System32; never search the current or
    // the executable's folder for a tool run elevated.
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(root).join("System32").join(name)
}

fn icacls(arguments: &[String]) -> io::Result<()> {
    run(Command::new(system_tool("icacls.exe")).args(arguments))
}

/// netsh needs `name="…"` quoted inside the argument, which ordinary argument
/// quoting would wrap again, so the command line is passed as written.
fn netsh(parts: &[&str]) -> io::Result<()> {
    let mut command = Command::new(system_tool("netsh.exe"));
    for part in parts {
        command.raw_arg(part);
    }
    run(&mut command)
}

fn run(command: &mut Command) -> io::Result<()> {
    let output = command.output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{} failed: {}",
            command.get_program().to_string_lossy(),
            String::from_utf8_lossy(&output.stdout).trim()
        )))
    }
}

/// The switch that makes every account's tray a client (see `client.rs`).
pub fn set_machine_sync(identifier: &str, enabled: bool) -> io::Result<()> {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    let path = format!(r"SOFTWARE\{identifier}");
    if enabled {
        let (key, _) = machine.create_subkey(&path)?;
        return key.set_value(super::client::MACHINE_SYNC_VALUE, &1_u32);
    }
    let Ok(key) = machine.open_subkey_with_flags(&path, winreg::enums::KEY_ALL_ACCESS) else {
        return Ok(());
    };
    match key.delete_value(super::client::MACHINE_SYNC_VALUE) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let info = key.query_info()?;
    drop(key);
    if info.values == 0 && info.sub_keys == 0 {
        machine.delete_subkey(&path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_come_from_system32() {
        let tool = system_tool("netsh.exe");
        assert!(tool.ends_with(r"System32\netsh.exe"));
        assert!(tool.is_absolute());
    }

    #[test]
    fn a_folder_this_account_created_is_not_trusted() {
        let directory = tempfile::tempdir().unwrap();
        // An elevated administrator's folders belong to the administrators by
        // default, as on CI runners; make this user the owner, as a standard
        // user's folder would be.
        let user = format!(
            "{}\\{}",
            std::env::var("USERDOMAIN").unwrap(),
            std::env::var("USERNAME").unwrap()
        );
        let set = Command::new(system_tool("icacls.exe"))
            .arg(directory.path())
            .args(["/setowner", &user, "/Q"])
            .status()
            .unwrap();
        assert!(set.success());
        assert!(!owned_by_system(directory.path()).unwrap());
    }

    #[test]
    fn a_folder_owned_by_system_is_trusted() {
        // ProgramData itself belongs to SYSTEM.
        let program_data = std::env::var_os("ProgramData").unwrap();
        assert!(owned_by_system(Path::new(&program_data)).unwrap());
    }
}
