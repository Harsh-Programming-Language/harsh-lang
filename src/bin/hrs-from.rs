// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Convert Rust source to Harsh.

use std::fs;
use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args().skip(1).any(|a| a == "--version" || a == "-V") {
        println!("hrs-from {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut input = None;
    let mut output = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            // A flag without its value is an error (1.0.0-rc.3, ChatGPT's
            // review of rc.2: `hrs-from s.rs -o` exited 0).
            "-o" => {
                i += 1;
                let Some(v) = args.get(i).filter(|v| !v.starts_with('-')) else {
                    eprintln!("hrs-from: `-o` needs a path\nusage: hrs-from <input.rs> [-o <output.hrs>]");
                    return ExitCode::from(2);
                };
                output = Some(v.clone());
            }
            "--raw" => {}
            s if input.is_none() => input = Some(s.to_string()),
            _ => {
                eprintln!("usage: hrs-from <input.rs> [-o <output.hrs>]");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    let Some(input) = input else {
        eprintln!("usage: hrs-from <input.rs> [-o <output.hrs>]");
        return ExitCode::from(2);
    };
    let src = match fs::read_to_string(&input) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("hrs-from: cannot read {}: {}", input, e);
            return ExitCode::FAILURE;
        }
    };
    // The converter's output goes through the formatter, so what it writes
    // is in the recommended layout.
    // `--raw`: the converter's own output, before the formatter.
    let raw = std::env::args().any(|a| a == "--raw");
    // `driver::convert_str` is the whole path (convert, format if sound,
    // doc examples); `--raw` skips only the formatter.
    let converted = if raw {
        harsh_lang::unbrace::convert(&src).map(|mut o| {
            let w = harsh_lang::unbrace::take_warnings();
            harsh_lang::docex::to_harsh_in(&mut o);
            (o, w)
        })
    } else {
        harsh_lang::driver::convert_str_warned(&src)
    };
    // What a macro's body kept as written for want of a binding is named,
    // never silent (the user's choice, 2026-10-12).
    let converted = converted.map(|(o, warnings)| {
        for w in warnings {
            eprintln!("hrs-from: {input}: {w}");
        }
        o
    });
    match converted {
        Ok(out) => match output {
            Some(p) => {
                if let Err(e) = fs::write(&p, out) {
                    eprintln!("hrs-from: cannot write {}: {}", p, e);
                    return ExitCode::FAILURE;
                }
            }
            None => print!("{}", out),
        },
        Err(e) => {
            eprintln!("hrs-from: {}", e);
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
