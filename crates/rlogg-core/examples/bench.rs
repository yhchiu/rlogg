//! Measures indexing, searching and random access on a real or generated log.
//!
//! ```text
//! cargo run --release --example bench -- generate big.log 10   # GiB
//! cargo run --release --example bench -- run big.log "ERROR.*timeout"
//! ```

use rlogg_core::document::{Document, Options};
use rlogg_core::query::{Query, QueryOptions};
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["generate", path, gib] => generate(Path::new(path), gib.parse()?)?,
        ["run", path, ref patterns @ ..] => run(Path::new(path), patterns)?,
        _ => eprintln!("usage: bench generate FILE GIB | bench run FILE [PATTERN]..."),
    }
    Ok(())
}

/// Writes log-like lines of about 110 bytes. The content is always the same.
fn generate(path: &Path, gib: f64) -> io::Result<()> {
    let mut out = BufWriter::with_capacity(1 << 20, File::create(path)?);
    let size = (gib * f64::from(1 << 30)) as u64;
    let (mut written, mut line, mut random) = (0, 0u64, 0x9E37_79B9_7F4A_7C15u64);
    let mut text = Vec::new();
    while written < size {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        let level = match random % 1000 {
            0 => "ERROR",
            1..=20 => "WARN ",
            21..=300 => "DEBUG",
            _ => "INFO ",
        };
        let (s, ms) = (line / 1000, line % 1000);
        let (h, m, s) = (s / 3600 % 24, s / 60 % 60, s % 60);
        text.clear();
        write!(
            text,
            "2026-01-01 {h:02}:{m:02}:{s:02}.{ms:03} {level} [worker-{:02}] ",
            random >> 8 & 31
        )?;
        match random >> 16 & 3 {
            0 => writeln!(
                text,
                "GET /api/v1/orders/{} 200 {}ms",
                random >> 40,
                random >> 20 & 1023
            )?,
            1 => writeln!(
                text,
                "cache miss for key user:{:x} in region eu-west",
                random >> 24
            )?,
            2 => writeln!(
                text,
                "connection to db-{} closed after timeout",
                random >> 30 & 15
            )?,
            _ => writeln!(
                text,
                "processed batch {} with {} items and no retries left over",
                random >> 44,
                random >> 32 & 4095
            )?,
        }
        out.write_all(&text)?;
        written += text.len() as u64;
        line += 1;
    }
    out.flush()
}

fn run(path: &Path, patterns: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let doc = Document::open(path, Options::default(), || {})?;
    let first = loop {
        if let Some(line) = doc.read_lines(0..1, 1000)?.pop() {
            break line;
        }
        std::thread::sleep(Duration::from_micros(200));
    };
    println!(
        "first line       {:>9.1?}  {:.40}...",
        start.elapsed(),
        first.text
    );
    while doc.status().loading {
        std::thread::sleep(Duration::from_millis(1));
    }
    let gib = doc.status().indexed as f64 / f64::from(1 << 30);
    let took = start.elapsed();
    println!(
        "index            {took:>9.1?}  {:.2} GiB/s, {} lines, index {} KiB",
        gib / took.as_secs_f64(),
        doc.line_count(),
        doc.index_memory() / 1024
    );

    let count = doc.line_count();
    let start = Instant::now();
    let pages = 200;
    for page in 0..pages {
        // Fifty unrelated lines, as in a filtered view with rare matches.
        let lines = (0..50).map(|i| (page * 7919 + i * 104_729) * 1009 % count);
        doc.read_lines(lines, 4096)?;
    }
    println!(
        "50 random lines  {:>9.1?}  average",
        start.elapsed() / pages as u32
    );

    for pattern in patterns {
        let start = Instant::now();
        doc.start_search(Arc::new(Query::new(pattern, QueryOptions::default())?));
        let search = doc.search().ok_or("no search")?;
        while search.is_running() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let took = start.elapsed();
        println!(
            "search           {took:>9.1?}  {:.2} GiB/s, {} matches for {pattern:?}",
            gib / took.as_secs_f64(),
            search.matches().len()
        );
    }
    Ok(())
}
