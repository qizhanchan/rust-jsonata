//! Scale checks for the 1 MB inputs called out in the task.

use jsonata_ext::moment::Moment;
use std::time::Instant;

fn picture_1mb() -> Vec<u8> {
    let unit = b"YYYY-MM-DD HH:mm:ss ";
    let mut out = Vec::with_capacity(1_100_000);
    while out.len() < 1_000_000 {
        out.extend_from_slice(unit);
    }
    out
}

#[test]
fn megabyte_format() {
    let picture = picture_1mb();
    let m = Moment::from_millis(1_704_153_600_000i64);
    let start = Instant::now();
    let mut out = Vec::new();
    m.format(Some(&picture), &mut out);
    let elapsed = start.elapsed();
    println!(
        "1MB format ({} bytes): {} bytes out in {:?}",
        picture.len(),
        out.len(),
        elapsed
    );
    assert!(!out.is_empty());
}

#[test]
fn megabyte_parse_format() {
    let picture = picture_1mb();
    let start = Instant::now();
    let m = Moment::parse_format(b"2024-01-02 03:04:05", &picture, 1_800_000_000_123);
    let elapsed = start.elapsed();
    println!(
        "1MB parse_format picture ({} bytes): valid={} in {:?}",
        picture.len(),
        m.is_valid(),
        elapsed
    );
    assert!(m.is_valid());
}

#[test]
fn megabyte_date_text() {
    let text = vec![b'9'; 1_000_000];
    let start = Instant::now();
    let m = Moment::parse(&text, 1_800_000_000_123);
    let elapsed = start.elapsed();
    println!(
        "1MB parse text ({} bytes): valid={} in {:?}",
        text.len(),
        m.is_valid(),
        elapsed
    );
    assert!(!m.is_valid());

    let letters = vec![b'a'; 1_000_000];
    let start = Instant::now();
    let m = Moment::parse(&letters, 1_800_000_000_123);
    let elapsed = start.elapsed();
    println!(
        "1MB parse letters ({} bytes): valid={} in {:?}",
        letters.len(),
        m.is_valid(),
        elapsed
    );
    assert!(!m.is_valid());
}

#[test]
fn megabyte_decode() {
    let text = vec![b'&'; 1_000_000];
    let start = Instant::now();
    let mut out = Vec::new();
    jsonata_ext::htmlentity::decode(&text, &mut out);
    let elapsed = start.elapsed();
    println!("1MB decode (&): {} bytes out in {:?}", out.len(), elapsed);
    assert_eq!(out.len(), text.len());
}
