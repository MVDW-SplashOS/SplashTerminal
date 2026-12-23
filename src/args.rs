//! What is asked on the command line. `-e` and `--` take all that follows,
//! as other programs expect from a terminal.

use gtk::glib;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub command: Option<Vec<OsString>>,
    pub folder: Option<PathBuf>,
    pub title: Option<String>,
    /// in the window that is there
    pub tab: bool,
}

pub const HELP: &str = "Usage: splash-terminal [OPTION…] [FOLDER] [-- COMMAND [ARGUMENT…]]

  -d, --working-directory=FOLDER  Begin in this folder
      --tab                       In a new tab of the last window
  -T, --title=TITLE               Name of the tab
  -e, -x, -- COMMAND…             Run this in place of your shell
      --version                   Show the version
  -h, --help                      Show this
";

/// GApplication reads the arguments first, and takes a `--` and its own options
/// out of them, even out of a command. Behind a sign it leaves them alone.
/// Escaped, because it wants text and names of files can be anything.
pub fn sealed(args: impl IntoIterator<Item = OsString>) -> Vec<String> {
    args.into_iter().enumerate().map(|(i, a)| format!("{}{}", if i == 0 { "" } else { "=" }, glib::Uri::escape_bytes(a.as_bytes(), None))).collect()
}

/// The arguments of [`sealed`], without the name of the program.
pub fn unsealed(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let open = |a: OsString| glib::Uri::unescape_bytes(a.to_str()?.strip_prefix('=')?, None).ok().map(|b| OsStr::from_bytes(&b).to_owned());
    args.into_iter().skip(1).map(|a| open(a.clone()).unwrap_or(a)).collect()
}

/// `cwd`: where the command line was given.
pub fn parse(args: impl IntoIterator<Item = OsString>, cwd: Option<&Path>) -> Result<Args, String> {
    let mut args = args.into_iter();
    let mut out = Args::default();
    let folder = |f: OsString| Some(cwd.map_or_else(|| PathBuf::from(&f), |c| c.join(&f)));
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        let (name, value) = match text.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n.to_owned(), Some(OsString::from(v))),
            _ => (text, None),
        };
        let mut value = || value.clone().or_else(|| args.next()).ok_or(format!("{name} needs a value"));
        match name.as_str() {
            "-d" | "-w" | "--working-directory" => out.folder = folder(value()?),
            "-T" | "-t" | "--title" => out.title = Some(value()?.to_string_lossy().into_owned()),
            "--tab" => out.tab = true,
            "--new-window" => out.tab = false,
            "--" | "-e" | "-x" => {
                let mut command: Vec<OsString> = args.by_ref().collect();
                // -e "htop -d 5", as xterm's users write
                if name != "--" && command.len() == 1 {
                    command = crate::pty::split(&command[0].to_string_lossy()).ok_or("Cannot understand the command")?;
                }
                if command.is_empty() {
                    return Err(format!("{name} needs a command"));
                }
                out.command = Some(command);
            }
            _ if name.starts_with('-') => return Err(format!("Unknown option {name}")),
            _ => out.folder = folder(arg),
        }
    }
    // programs start us with their own folder: only then it is the wish
    if out.folder.is_none() {
        out.folder = cwd.map(Into::into);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Args, String> {
        parse(args.iter().map(Into::into), Some("/home/me".as_ref()))
    }

    #[test]
    fn sealing() {
        let mut given: Vec<OsString> = ["me", "--", "git", "=", "", "--", "é%20 b"].map(Into::into).into();
        given.push(OsStr::from_bytes(b"/tmp/\xff").to_owned());
        assert_eq!(sealed(given.clone())[1], "=--");
        assert_eq!(unsealed(sealed(given.clone()).into_iter().map(Into::into)), given[1..]);
    }

    #[test]
    fn options() {
        let a = p(&["--tab", "--title=x=y", "-d", "src", "--", "ls", "-e", "a b"]).unwrap();
        assert_eq!(a, Args { command: Some(vec!["ls".into(), "-e".into(), "a b".into()]), folder: Some("/home/me/src".into()), title: Some("x=y".into()), tab: true });
        assert_eq!(p(&["-e", "htop -d 5"]).unwrap().command.unwrap(), ["htop", "-d", "5"]);
        assert_eq!(p(&["-x", "vim", "a b"]).unwrap().command.unwrap(), ["vim", "a b"]);
        assert_eq!(p(&["/tmp"]).unwrap().folder.unwrap(), Path::new("/tmp"));
        assert_eq!(p(&[]).unwrap(), Args { folder: Some("/home/me".into()), ..Args::default() });
        for wrong in [&["-e"][..], &["--title"], &["--nonsense"], &["-e", "'"]] {
            assert!(p(wrong).is_err(), "{wrong:?}");
        }
    }
}
