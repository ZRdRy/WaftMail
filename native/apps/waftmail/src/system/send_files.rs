//! 用 Waft 发送: files and folders another program wants in a new letter. They come from
//! Explorer's menu (explorer_menu.rs), or from the command line as
//! `--send attach|zip|7z PATH…`, which takes the rest of the line. This start opens the letter
//! itself, or hands the files to the Waft that is running (single_instance.rs).
//!
//! Only a letter opens, with the files in it: who gets it and when it goes is the user's.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use base64::engine::general_purpose::STANDARD_NO_PAD as BASE64;
use base64::Engine as _;

use crate::compose::SendFormat;

#[derive(Clone, Debug, PartialEq)]
pub struct SendFiles {
    pub format: SendFormat,
    pub paths: Vec<PathBuf>,
}

impl SendFiles {
    /// Splits `--send FORMAT PATH…` off the end of the arguments.
    pub fn split_off(args: &mut Vec<OsString>) -> Result<Option<Self>, String> {
        let Some(at) = args.iter().position(|a| a == "--send") else { return Ok(None) };
        let mut rest = args.split_off(at).into_iter().skip(1);
        let format = rest.next().unwrap_or_default();
        let format = format.to_str().and_then(SendFormat::parse).ok_or("--send takes attach, zip or 7z, then the files")?;
        // Taken from here: the running Waft has another working directory.
        let paths: Vec<PathBuf> = rest.map(|p| std::path::absolute(&p).unwrap_or_else(|_| p.into())).collect();
        if paths.is_empty() {
            return Err("--send: no files".into());
        }
        Ok(Some(SendFiles { format, paths }))
    }

    /// One line for the running Waft. A file name can hold anything, a line break included, so
    /// each path goes as the bytes the system has for it.
    pub fn encode(&self) -> String {
        let paths: Vec<String> = self.paths.iter().map(|p| BASE64.encode(to_bytes(p.as_os_str()))).collect();
        format!("{} {}", self.format.name(), paths.join(","))
    }

    pub fn decode(line: &str) -> Option<Self> {
        let (format, paths) = line.split_once(' ')?;
        let paths = paths.split(',').map(|p| from_bytes(BASE64.decode(p).ok()?).map(PathBuf::from)).collect::<Option<Vec<_>>>()?;
        Some(SendFiles { format: SendFormat::parse(format)?, paths })
    }
}

#[cfg(unix)]
fn to_bytes(text: &OsStr) -> Vec<u8> {
    std::os::unix::ffi::OsStrExt::as_bytes(text).to_vec()
}

#[cfg(unix)]
fn from_bytes(bytes: Vec<u8>) -> Option<OsString> {
    (!bytes.is_empty()).then(|| std::os::unix::ffi::OsStringExt::from_vec(bytes))
}

#[cfg(windows)]
fn to_bytes(text: &OsStr) -> Vec<u8> {
    std::os::windows::ffi::OsStrExt::encode_wide(text).flat_map(u16::to_le_bytes).collect()
}

#[cfg(windows)]
fn from_bytes(bytes: Vec<u8>) -> Option<OsString> {
    let wide: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    (!wide.is_empty() && bytes.len() % 2 == 0).then(|| std::os::windows::ffi::OsStringExt::from_wide(&wide))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_command_line_names_a_format_and_files() {
        let mut line = args(&["--data-dir", "d", "--send", "zip", "a b.txt", "--minimized"]);
        let sent = SendFiles::split_off(&mut line).unwrap().unwrap();
        assert_eq!(line, args(&["--data-dir", "d"]));
        assert_eq!(sent.format, SendFormat::Zip);
        // Everything after it is a file, found from any working directory.
        assert_eq!(sent.paths.len(), 2);
        assert!(sent.paths.iter().all(|p| p.is_absolute()) && sent.paths[1].ends_with("--minimized"));
        assert_eq!(SendFiles::split_off(&mut args(&["--lang", "en"])), Ok(None));
        assert!(SendFiles::split_off(&mut args(&["--send"])).is_err());
        assert!(SendFiles::split_off(&mut args(&["--send", "zip"])).is_err());
        assert!(SendFiles::split_off(&mut args(&["--send", "rar", "a"])).is_err());
    }

    #[test]
    fn any_file_name_survives_the_hand_over() {
        let sent = SendFiles { format: SendFormat::Attach, paths: ["/a, b/项目\n资料.txt", "/x y"].map(PathBuf::from).to_vec() };
        let line = sent.encode();
        assert!(!line.contains('\n'));
        assert_eq!(SendFiles::decode(&line), Some(sent));
        assert_eq!(SendFiles::decode("zip "), None);
        assert_eq!(SendFiles::decode("rar L2E"), None);
        assert_eq!(SendFiles::decode("zip !!"), None);
    }
}
