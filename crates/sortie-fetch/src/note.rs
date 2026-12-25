//! The note beside an unfinished download: where it comes from, so that the
//! rest is only added to the same file. Four lines of text.

use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Note {
    pub url: String,
    pub range: Option<Range<u64>>,
    /// What the server says to tell versions of the file apart.
    pub tag: String,
    /// Size of the whole file on the server.
    pub whole: Option<u64>,
    /// Size of the part that is wanted.
    pub total: Option<u64>,
}

fn place(to: &Path) -> PathBuf {
    let mut name = to.as_os_str().to_owned();
    name.push(".from");
    PathBuf::from(name)
}

impl Note {
    pub fn load(to: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(place(to)).ok()?;
        let mut lines = text.lines();
        let url = lines.next()?.to_owned();
        let range = match lines.next()? {
            "" => None,
            r => {
                let (start, end) = r.split_once(' ')?;
                Some(start.parse().ok()?..end.parse().ok()?)
            }
        };
        let tag = lines.next()?.to_owned();
        let (whole, total) = lines.next()?.split_once(' ')?;
        Some(Self {
            url,
            range,
            tag,
            whole: whole.parse().ok(),
            total: total.parse().ok(),
        })
    }

    pub fn save(&self, to: &Path) -> io::Result<()> {
        let size = |n: Option<u64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
        let range = self
            .range
            .as_ref()
            .map_or_else(String::new, |r| format!("{} {}", r.start, r.end));
        let text = format!(
            "{}\n{range}\n{}\n{} {}\n",
            self.url,
            self.tag,
            size(self.whole),
            size(self.total)
        );
        std::fs::write(place(to), text)
    }

    pub fn remove(to: &Path) {
        // It is mostly not there, and useless without the download.
        let _ = std::fs::remove_file(place(to));
    }
}
