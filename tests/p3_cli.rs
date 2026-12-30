//! `rt93-p3` as a shell meets it. Without a sound card: `--audio null`.
#![cfg(feature = "p3")]

use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

fn rt93(args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_rt93-p3"));
    c.args(args).stdin(Stdio::null()).stderr(Stdio::piped());
    c
}

/// How it ended and what it complained of, if it does within `secs`.
fn ends(mut c: Child, secs: u64) -> (ExitStatus, String) {
    let from = Instant::now();
    while c.try_wait().unwrap().is_none() {
        if from.elapsed() > Duration::from_secs(secs) {
            c.kill().unwrap();
            c.wait().unwrap();
            panic!("still there after {secs} s");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = c.wait_with_output().unwrap();
    (
        out.status,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// A panic would end it without a card's DSP being put back as it should.
#[test]
fn a_player_nobody_reads_closes_and_does_not_panic() {
    // Closed before it says anything, or in the middle of the status line.
    for after in [0, 1500] {
        let mut c = rt93(&["play", "jane-7", "--audio", "null"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(after));
        drop(c.stdout.take());
        let (status, said) = ends(c, 20);
        assert!(status.success(), "{status}: {said}");
        assert_eq!(said, "");
    }
}

#[test]
fn a_full_disk_is_said_and_no_panic() {
    let full = std::fs::OpenOptions::new().write(true).open("/dev/full");
    let c = rt93(&["play", "jane-7", "--audio", "null"])
        .stdout(full.unwrap())
        .spawn()
        .unwrap();
    let (status, said) = ends(c, 20);
    assert_eq!(status.code(), Some(1), "{said}");
    assert!(
        said.starts_with("rt93-p3: ") && !said.contains("panic"),
        "{said}"
    );
}

#[test]
fn the_desktop_s_effects_are_not_asked_of_a_card() {
    let mut c = rt93(&["bench", "jane-7", "--ref", "--fx"]);
    let (status, said) = ends(c.stdout(Stdio::null()).spawn().unwrap(), 20);
    assert_eq!(status.code(), Some(1));
    assert!(said.contains("--ref or --fx"), "{said}");
}
