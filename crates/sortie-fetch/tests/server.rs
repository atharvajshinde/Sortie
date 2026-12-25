//! Downloads from a small server on this computer that can misbehave.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sortie_fetch::{FetchError, Progress, Request, fetch, forget, unfinished};

/// How the server behaves.
#[derive(Clone, Default)]
struct Manner {
    /// Cuts each of the first answers after so many bytes.
    cuts: Vec<usize>,
    /// Sends whole files only.
    no_ranges: bool,
    /// Waits this long after every kilobyte.
    slow: Option<Duration>,
    tag: &'static str,
}

struct Server {
    address: String,
    manner: Arc<Mutex<Manner>>,
    /// Head of each request.
    asked: Arc<Mutex<Vec<String>>>,
}

fn content() -> Vec<u8> {
    (0..300_000u32).map(|i| (i * 7 + i / 251) as u8).collect()
}

impl Server {
    fn start(manner: Manner) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
        let address = format!("http://{}", listener.local_addr().expect("address"));
        let manner = Arc::new(Mutex::new(manner));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (m, a) = (manner.clone(), asked.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                answer(stream, &m, &a);
            }
        });
        Self {
            address,
            manner,
            asked,
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("lock").clone()
    }
}

fn answer(mut stream: std::net::TcpStream, manner: &Mutex<Manner>, asked: &Mutex<Vec<String>>) {
    let mut head = String::new();
    let mut lines = BufReader::new(stream.try_clone().expect("clone"));
    while lines.read_line(&mut head).unwrap_or(0) > 2 {}
    asked.lock().expect("lock").push(head.clone());
    let (cut, m) = {
        let mut m = manner.lock().expect("lock");
        let cut = (!m.cuts.is_empty()).then(|| m.cuts.remove(0));
        (cut, m.clone())
    };
    let path = head.split(' ').nth(1).unwrap_or_default();
    let say = |s: &mut std::net::TcpStream, t: String| s.write_all(t.as_bytes());
    if path == "/moved" {
        let _ = say(
            &mut stream,
            "HTTP/1.1 302 Found\r\nLocation: /file\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
        );
        return;
    }
    if path != "/file" {
        let _ = say(
            &mut stream,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
        );
        return;
    }
    let all = content();
    let range = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("range: bytes=")
                .map(str::to_owned)
        })
        .filter(|_| !m.no_ranges);
    let (status, place, body) = match range {
        Some(r) => {
            let (a, b) = r.trim().split_once('-').expect("range");
            let a: usize = a.parse().expect("start");
            let b = b.parse().map_or(all.len(), |b: usize| b + 1);
            let place = format!("Content-Range: bytes {a}-{}/{}\r\n", b - 1, all.len());
            ("206 Partial Content", place, &all[a..b])
        }
        None => ("200 OK", String::new(), &all[..]),
    };
    let _ = say(
        &mut stream,
        format!(
            "HTTP/1.1 {status}\r\n{place}ETag: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            m.tag,
            body.len()
        ),
    );
    for part in body[..cut.unwrap_or(body.len()).min(body.len())].chunks(1000) {
        if stream.write_all(part).is_err() {
            return;
        }
        if let Some(t) = m.slow {
            std::thread::sleep(t);
        }
    }
}

fn request(server: &Server, path: &str, name: &str) -> Request {
    let dir = std::env::temp_dir().join(format!("sortie-fetch-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Request {
        url: format!("{}{path}", server.address),
        to: dir.join("file.part"),
        range: None,
        spare_bytes: 0,
    }
}

fn clean(r: &Request) {
    let _ = std::fs::remove_dir_all(r.to.parent().expect("folder"));
}

fn read(to: &PathBuf) -> Vec<u8> {
    std::fs::read(to).expect("reads")
}

#[test]
fn a_whole_file_comes_through_a_redirect() {
    let s = Server::start(Manner::default());
    let r = request(&s, "/moved", "whole");
    let p = Progress::default();
    assert_eq!(fetch(&r, &p).expect("downloads"), 300_000);
    assert_eq!(read(&r.to), content());
    assert_eq!((p.done_bytes(), p.total_bytes()), (300_000, Some(300_000)));
    let head = s.asked()[0].to_ascii_lowercase();
    assert!(head.contains("user-agent: downloader/1.0"), "{head}");
    assert!(!head.contains("sortie"), "{head}");
    forget(&r.to).expect("forgets");
    assert_eq!(
        std::fs::read_dir(r.to.parent().expect("dir"))
            .expect("dir")
            .count(),
        0
    );
    clean(&r);
}

#[test]
fn a_cut_connection_goes_on_where_it_stopped() {
    let s = Server::start(Manner {
        cuts: vec![100_000, 50_000],
        ..Manner::default()
    });
    let r = request(&s, "/file", "cut");
    fetch(&r, &Progress::default()).expect("downloads");
    assert_eq!(read(&r.to), content());
    let asked = s.asked();
    assert_eq!(asked.len(), 3);
    assert!(
        asked[1]
            .to_ascii_lowercase()
            .contains("range: bytes=100000-")
    );
    assert!(
        asked[2]
            .to_ascii_lowercase()
            .contains("range: bytes=150000-")
    );
    clean(&r);
}

#[test]
fn a_cancelled_download_goes_on_later() {
    let s = Server::start(Manner {
        slow: Some(Duration::from_millis(5)),
        ..Manner::default()
    });
    let r = request(&s, "/file", "cancel");
    let p = Progress::default();
    let worker = {
        let (r, p) = (r.clone(), p.clone());
        std::thread::spawn(move || fetch(&r, &p))
    };
    while p.done_bytes() < 20_000 {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(matches!(
        fetch(&r, &Progress::default()),
        Err(FetchError::Busy)
    ));
    p.cancel();
    let end = worker.join().expect("thread");
    assert!(matches!(end, Err(FetchError::Cancelled)), "{end:?}");
    let (have, total) = unfinished(&r.to).expect("something is kept");
    assert!((20_000..300_000).contains(&have));
    assert_eq!(total, 300_000);
    s.manner.lock().expect("lock").slow = None;
    fetch(&r, &Progress::default()).expect("downloads");
    assert_eq!(read(&r.to), content());
    let last = s.asked().pop().expect("asked").to_ascii_lowercase();
    assert!(last.contains(&format!("range: bytes={have}-")), "{last}");
    clean(&r);
}

#[test]
fn a_changed_file_or_a_plain_server_starts_again() {
    for no_ranges in [false, true] {
        let s = Server::start(Manner {
            tag: "\"new\"",
            no_ranges,
            ..Manner::default()
        });
        let r = request(&s, "/file", if no_ranges { "plain" } else { "changed" });
        std::fs::create_dir_all(r.to.parent().expect("folder")).expect("folder");
        std::fs::write(&r.to, vec![9u8; 5000]).expect("writes");
        let note = format!("{}\n\n\"old\"\n300000 300000\n", r.url);
        std::fs::write(r.to.with_extension("part.from"), note).expect("writes");
        assert_eq!(unfinished(&r.to), Some((5000, 300_000)));
        fetch(&r, &Progress::default()).expect("downloads");
        assert_eq!(read(&r.to), content());
        clean(&r);
    }
}

#[test]
fn a_piece_of_a_file_is_fetched_and_taken_up_again() {
    let s = Server::start(Manner {
        cuts: vec![400],
        ..Manner::default()
    });
    let mut r = request(&s, "/file", "piece");
    r.range = Some(1000..3000);
    assert_eq!(fetch(&r, &Progress::default()).expect("downloads"), 2000);
    assert_eq!(read(&r.to), content()[1000..3000]);
    assert!(
        s.asked()[1]
            .to_ascii_lowercase()
            .contains("range: bytes=1400-2999")
    );
    s.manner.lock().expect("lock").no_ranges = true;
    forget(&r.to).expect("forgets");
    let e = fetch(&r, &Progress::default());
    assert!(matches!(e, Err(FetchError::NoRanges)), "{e:?}");
    clean(&r);
}

#[test]
fn refusals_are_told_apart() {
    let s = Server::start(Manner::default());
    let r = request(&s, "/nothing", "missing");
    let e = fetch(&r, &Progress::default());
    assert!(matches!(e, Err(FetchError::NotFound)), "{e:?}");

    let mut big = request(&s, "/file", "big");
    big.spare_bytes = u64::MAX / 4;
    let e = fetch(&big, &Progress::default());
    assert!(matches!(e, Err(FetchError::DiskFull { .. })), "{e:?}");

    // A port that nobody listens on.
    let free = TcpListener::bind("127.0.0.1:0").expect("binds");
    let mut gone = r.clone();
    gone.url = format!("http://{}/file", free.local_addr().expect("address"));
    drop(free);
    let e = fetch(&gone, &Progress::default());
    assert!(matches!(e, Err(FetchError::Offline { .. })), "{e:?}");

    let mut unsafe_one = r.clone();
    unsafe_one.url = "http://example.com/file".to_owned();
    let e = fetch(&unsafe_one, &Progress::default());
    assert!(matches!(e, Err(FetchError::Odd(_))), "{e:?}");
    clean(&r);
    clean(&big);
}
