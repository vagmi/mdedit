//! The `mdedit` shell command, as VS Code's "Install 'code' command in PATH":
//! a link in `/usr/local/bin` to the script inside the app bundle
//! (`Contents/Resources/bin/mdedit`), which hands its paths to the app with
//! `open -a`. When `/usr/local/bin` isn't writable the change is made through
//! macOS's administrator prompt.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, bail};

/// Where the command is installed.
pub const LINK: &str = "/usr/local/bin/mdedit";

/// The script inside the running app's bundle; `None` when the app isn't
/// running from a bundle (a `cargo run` build).
pub fn script_in_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    script_for(&exe)
}

fn script_for(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let is_bundle = macos.file_name()? == "MacOS" && contents.file_name()? == "Contents";
    let script = contents.join("Resources/bin/mdedit");
    (is_bundle && script.is_file()).then_some(script)
}

/// Whether `target` is an mdedit command script (inside some mdedit.app).
fn is_ours(target: &Path) -> bool {
    target.ends_with("Contents/Resources/bin/mdedit")
}

/// Links `LINK` to `script`. Returns what to tell the user.
pub fn install(script: &Path) -> anyhow::Result<String> {
    let link = Path::new(LINK);
    match std::fs::read_link(link) {
        Ok(target) if target == script => return Ok(format!("The mdedit command is already installed in {LINK}.")),
        // another mdedit.app's (an older copy): replaced
        Ok(target) if is_ours(&target) => {}
        Ok(target) => bail!("{LINK} already links to {}; remove it first.", target.display()),
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        // there but not a link: someone else's file
        Err(_) => bail!("{LINK} already exists and isn't mdedit's; remove it first."),
    }
    let direct = (|| {
        std::fs::create_dir_all(link.parent().expect("has a folder"))?;
        let _ = std::fs::remove_file(link);
        std::os::unix::fs::symlink(script, link)
    })();
    match direct {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            let cmd = format!("mkdir -p /usr/local/bin && ln -sfn {} {}", shell_quote(&script.to_string_lossy()), shell_quote(LINK));
            as_admin(&cmd, "mdedit wants to install the mdedit command in /usr/local/bin.")?;
        }
        Err(err) => return Err(err).with_context(|| format!("couldn't create {LINK}")),
    }
    Ok(format!("Installed the mdedit command in {LINK}. Run `mdedit .` in a folder to open it."))
}

/// Removes `LINK` if it's an mdedit command.
pub fn uninstall() -> anyhow::Result<String> {
    let link = Path::new(LINK);
    if std::fs::symlink_metadata(link).is_err() {
        return Ok(format!("The mdedit command isn't installed in {LINK}."));
    }
    if !std::fs::read_link(link).is_ok_and(|t| is_ours(&t)) {
        bail!("{LINK} isn't mdedit's command; leaving it alone.");
    }
    match std::fs::remove_file(link) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            as_admin(&format!("rm {}", shell_quote(LINK)), "mdedit wants to remove the mdedit command from /usr/local/bin.")?;
        }
        Err(err) => return Err(err).with_context(|| format!("couldn't remove {LINK}")),
    }
    Ok(format!("Removed the mdedit command from {LINK}."))
}

/// Runs `cmd` with administrator rights through macOS's own password prompt.
fn as_admin(cmd: &str, prompt: &str) -> anyhow::Result<()> {
    let script = format!("do shell script {} with prompt {} with administrator privileges", applescript_string(cmd), applescript_string(prompt));
    let out = Command::new("/usr/bin/osascript").arg("-e").arg(script).output().context("couldn't run osascript")?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    // -128: the user cancelled the prompt
    if err.contains("(-128)") {
        bail!("Cancelled.");
    }
    bail!("{}", err.trim())
}

/// `s` as one shell word.
fn shell_quote(s: &str) -> String { format!("'{}'", s.replace('\'', r"'\''")) }

/// `s` as an AppleScript string literal.
fn applescript_string(s: &str) -> String { format!("\"{}\"", s.replace('\\', r"\\").replace('"', "\\\"")) }

#[cfg(test)]
mod tests {
    use super::{applescript_string, is_ours, script_for, shell_quote};
    use std::path::Path;

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("/Applications/My mdedit's.app"), r"'/Applications/My mdedit'\''s.app'");
        assert_eq!(applescript_string(r#"ln -s 'a "b"' c\d"#), r#""ln -s 'a \"b\"' c\\d""#);
    }

    #[test]
    fn finds_the_script_only_in_a_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let contents = dir.path().join("mdedit.app/Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        std::fs::create_dir_all(contents.join("Resources/bin")).unwrap();
        std::fs::write(contents.join("Resources/bin/mdedit"), "").unwrap();
        assert_eq!(script_for(&contents.join("MacOS/mdedit")), Some(contents.join("Resources/bin/mdedit")));
        assert_eq!(script_for(&dir.path().join("target/debug/mdedit")), None);
        assert!(is_ours(Path::new("/Applications/mdedit.app/Contents/Resources/bin/mdedit")));
        assert!(!is_ours(Path::new("/opt/homebrew/bin/mdedit")));
    }
}
