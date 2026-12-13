//! Only the user's own GUI executable belongs in Run. Never include a token.
use std::{env, os::windows::process::CommandExt, process::Command};
const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "143 Octagon Sync";
fn reg() -> Option<Command> {
    let system = std::path::PathBuf::from(env::var_os("SystemRoot")?)
        .join("System32")
        .join("reg.exe");
    if !system.is_absolute() {
        return None;
    }
    let mut cmd = Command::new(system);
    cmd.creation_flags(0x08000000);
    Some(cmd)
}
pub fn enabled() -> bool {
    reg()
        .and_then(|mut c| c.args(["query", KEY, "/v", NAME]).output().ok())
        .is_some_and(|r| r.status.success())
}
pub fn set(enable: bool) -> bool {
    let Some(mut cmd) = reg() else { return false };
    if enable {
        let Ok(p) = env::current_exe() else {
            return false;
        };
        let mut quoted = std::ffi::OsString::from("\"");
        quoted.push(p);
        quoted.push("\"");
        if quoted.len() >= 260 {
            return false;
        }
        cmd.args(["add", KEY, "/v", NAME, "/t", "REG_SZ", "/d"])
            .arg(quoted)
            .arg("/f");
    } else {
        cmd.args(["delete", KEY, "/v", NAME, "/f"]);
    }
    cmd.output().is_ok_and(|r| r.status.success()) && enabled() == enable
}
