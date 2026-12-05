// SPDX-License-Identifier: GPL-3.0-or-later
//! famulus-bundle: lays out Famulus.app from built binaries and writes its
//! Info.plist. Signing, the disk image and notarization are scripts/macos/'s job.

mod layout;
mod plist;

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: famulus-bundle --bin-dir <dir> --out <Famulus.app> --build <number>";

struct Options {
    bin_dir: PathBuf,
    out: PathBuf,
    build: u64,
}

fn parse(args: Vec<String>) -> Result<Options, String> {
    let (mut bin_dir, mut out, mut build) = (None, None, None);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--bin-dir" => bin_dir = Some(PathBuf::from(value)),
            "--out" => out = Some(PathBuf::from(value)),
            "--build" => build = Some(plist::build_number(&value)?),
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    Ok(Options {
        bin_dir: bin_dir.ok_or("--bin-dir is required")?,
        out: out.ok_or("--out is required")?,
        build: build.ok_or("--build is required")?,
    })
}

fn main() -> ExitCode {
    let args: Option<Vec<String>> = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string().ok())
        .collect();
    let options = match args
        .ok_or_else(|| "arguments must be UTF-8".to_owned())
        .and_then(parse)
    {
        Ok(options) => options,
        Err(e) => {
            eprintln!("{USAGE}\nfamulus-bundle: {e}");
            return ExitCode::from(2);
        }
    };
    let result = plist::short_version(env!("CARGO_PKG_VERSION"))
        .map(|short| plist::info_plist(&plist::BundleInfo::famulus(&short, options.build)))
        .and_then(|info| {
            layout::create_bundle(&options.bin_dir, &options.out, &info).map_err(|e| e.to_string())
        });
    match result {
        Ok(()) => {
            println!("{}", options.out.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("famulus-bundle: {e}");
            ExitCode::FAILURE
        }
    }
}
