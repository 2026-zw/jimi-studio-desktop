use std::{
    collections::VecDeque,
    env,
    fs::File,
    io::{self, BufReader, Seek, SeekFrom, Write},
    path::PathBuf,
    thread,
    time::Duration,
};

use jimi_serial_prototype::{
    agent::{self, SessionState},
    storage,
};
use serde::Deserialize;

const USAGE: &str = "jimi-serial-logs sessions [--root DIR]\n\
     jimi-serial-logs --port COM12 [--root DIR] [--tail N | --after SEQ] [--follow | --through SEQ] [--text]\n\
     jimi-serial-logs <serial.jsonl 或会话目录> [--tail N | --after SEQ] [--follow | --through SEQ] [--text]";

enum Start {
    Tail(usize),
    After(u64),
}

#[derive(Deserialize)]
struct Cursor {
    seq: u64,
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let Some(path) = args.next() else {
        println!("{USAGE}");
        return Ok(());
    };
    if path == "--help" || path == "-h" {
        println!("{USAGE}");
        return Ok(());
    }
    let discovery = path == "sessions";
    let port = if path == "--port" {
        let name = args.next().ok_or(USAGE)?;
        Some(agent::normalize_port(&name.to_string_lossy()).ok_or("invalid COM port")?)
    } else {
        None
    };
    let mut root = None;
    let mut start = None;
    let mut follow = false;
    let mut text = false;
    let mut through: Option<u64> = None;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--root") if (discovery || port.is_some()) && root.is_none() => {
                root = Some(PathBuf::from(args.next().ok_or(USAGE)?));
            }
            Some("--tail" | "--after") if !discovery && start.is_none() => {
                let amount = args
                    .next()
                    .and_then(|value| value.into_string().ok())
                    .ok_or(USAGE)?;
                start = Some(if flag == "--tail" {
                    let count: usize = amount.parse()?;
                    if !(1..=10_000).contains(&count) {
                        return Err("--tail 需要 1 到 10000 条".into());
                    }
                    Start::Tail(count)
                } else {
                    Start::After(amount.parse()?)
                });
            }
            Some("--through") if !discovery && through.is_none() => {
                through = Some(
                    args.next()
                        .and_then(|value| value.into_string().ok())
                        .ok_or(USAGE)?
                        .parse()?,
                );
            }
            Some("--follow") if !discovery => follow = true,
            Some("--text") if !discovery => text = true,
            _ => return Err(USAGE.into()),
        }
    }
    if follow && through.is_some() {
        return Err("--follow 和 --through 不能同时使用".into());
    }
    let mut path = if discovery || port.is_some() {
        let root =
            root.unwrap_or_else(|| storage::default_log_root(storage::settings_path().as_deref()));
        if root.as_os_str().is_empty() {
            return Err("log directory is not configured; pass --root DIR".into());
        }
        let sessions = agent::sessions(&root, port.as_deref())?;
        if discovery {
            println!(
                "{}",
                serde_json::json!({ "schema_version": 1, "sessions": sessions })
            );
            return Ok(());
        }
        let mut active = sessions
            .into_iter()
            .filter(|session| session.info.state == SessionState::Monitoring);
        let selected = active
            .next()
            .ok_or("no active session for the requested port")?;
        if active.next().is_some() {
            return Err("multiple active sessions; use the exact log path".into());
        }
        selected.log_file
    } else {
        PathBuf::from(path)
    };
    if path.is_dir() {
        path.push("serial.jsonl");
    }
    let mut reader = BufReader::new(File::open(path)?);
    let mut line = Vec::new();
    let after = match start.unwrap_or(Start::Tail(50)) {
        Start::Tail(count) => {
            let mut offsets = VecDeque::new();
            let mut offset = 0;
            while let Some(record) = agent::read_log_record::<Cursor>(&mut reader, &mut line)? {
                if through.is_some_and(|last| record.seq > last) {
                    break;
                }
                offsets.push_back(offset);
                offset += line.len() as u64;
                if offsets.len() > count {
                    offsets.pop_front();
                }
            }
            if let Some(offset) = offsets.front() {
                reader.seek(SeekFrom::Start(*offset))?;
            }
            0
        }
        Start::After(seq) => seq,
    };
    let mut output = io::stdout().lock();
    loop {
        while let Some(Cursor { seq }) = agent::read_log_record(&mut reader, &mut line)? {
            if through.is_some_and(|last| seq > last) {
                break;
            }
            if seq > after {
                if text {
                    agent::write_log_text(&mut output, &serde_json::from_slice(&line)?)?;
                } else {
                    output.write_all(&line)?;
                }
            }
        }
        output.flush()?;
        if !follow {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
