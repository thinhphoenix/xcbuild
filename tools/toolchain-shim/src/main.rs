//! toolchain-shim: a multicall binary (busybox-style, dispatch on argv[0])
//! presenting the Apple build tools xcbuild expects, backed by Linux
//! clang/lld/LLVM tools. Install by symlinking this binary under tool
//! names (clang, ld, libtool, plutil, ...) into a toolchain's usr/bin.
//!
//! Modes:
//!   clang/clang++/cc/c++/gcc/g++  -> translate flags, exec system clang;
//!                                    link invocations go to ld64.lld directly
//!   ld                            -> translate to ld64.lld
//!   libtool                       -> llvm-ar (static) / ld64.lld -dylib
//!   lipo/dsymutil/strip/nmedit/ranlib -> llvm-* passthrough
//!   plutil / PlistBuddy           -> plist crate subset
//!   actool/ibtool/codesign/swiftc -> loud stub (later phases)

use std::env;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{exit, Command};

/// Resolve a host tool by candidate names in /usr/sbin then /usr/bin.
/// Distros differ here (e.g. Arch ships `dsymutil`, others ship
/// `llvm-dsymutil`); fall back to the first candidate so exec produces
/// the usual "failed to exec" diagnostic if nothing is found.
fn resolve(candidates: &[&str]) -> String {
    for name in candidates {
        for dir in ["/usr/sbin", "/usr/bin"] {
            let p = format!("{dir}/{name}");
            if Path::new(&p).exists() {
                return p;
            }
        }
    }
    candidates[0].to_string()
}

fn clang_program(cpp: bool) -> String {
    if cpp {
        resolve(&["clang++"])
    } else {
        resolve(&["clang"])
    }
}

fn ld64_program() -> String {
    resolve(&["ld64.lld"])
}

fn tool_name() -> String {
    env::args_os()
        .next()
        .map(|a| {
            Path::new(&a)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| a.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| "toolchain-shim".to_string())
}

fn args() -> Vec<String> {
    env::args_os().skip(1).map(|a| a.to_string_lossy().to_string()).collect()
}

fn exec(program: &str, argv: &[String]) -> ! {
    let status = Command::new(program)
        .args(argv)
        .status()
        .unwrap_or_else(|e| {
            eprintln!("{program}: failed to exec: {e}");
            exit(127)
        });
    exit(status.code().unwrap_or(1));
}

// ---------- deployment target helpers ----------

fn deployment_from_flag(arg: &str) -> Option<(String, String)> {
    // -mios-version-min=27.3 -> ("ios", "27.3"), -mmacosx-version-min=... -> ("macos", ...)
    let rest = arg.strip_prefix("-m")?;
    let (plat, ver) = rest.split_once("-version-min=")?;
    let platform = match plat {
        "ios" | "iphoneos" => "ios",
        "macosx" => "macos",
        "tvos" => "tvos",
        "watchos" => "watchos",
        "xros" => "xros",
        other => other,
    };
    Some((platform.to_string(), ver.to_string()))
}

fn triple_platform(triple: &str) -> Option<(&str, &str)> {
    // arm64-apple-ios27.3 -> ("ios", "27.3"); x86_64-apple-macosx14.0 -> ("macos", "14.0")
    let mut parts = triple.splitn(4, '-');
    let _arch = parts.next()?;
    let _vendor = parts.next()?;
    let os = parts.next()?;
    let platform = match os {
        "ios" | "iphoneos" => "ios",
        "macosx" => "macos",
        "tvos" => "tvos",
        "watchos" => "watchos",
        "xros" => "xros",
        other => other,
    };
    let version = os
        .chars()
        .find(|c| c.is_ascii_digit())
        .map(|_| {
            let i = os.find(|c: char| c.is_ascii_digit()).unwrap();
            &os[i..]
        })
        .unwrap_or("12.0");
    Some((platform, version))
}

fn is_link_invocation(argv: &[String]) -> bool {
    if argv.iter().any(|a| a == "-v" || a == "--version" || a == "-dumpmachine") {
        return false;
    }
    let compile_only = ["-c", "-E", "-S", "-M", "-MM", "-fsyntax-only", "-emit-llvm"];
    if argv.iter().any(|a| compile_only.contains(&a.as_str())) {
        return false;
    }
    // -M* dependency-generation variants are compile-mode too
    if argv.iter().any(|a| a.starts_with("-MMD") || a.starts_with("-MD")) {
        return false;
    }
    argv.iter().any(|a| a == "-o")
}

// ---------- link translation (clang-style args -> ld64.lld args) ----------

fn translate_link(argv: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut arch: Option<String> = None;
    let mut platform_version: Option<(String, String)> = None;
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        let next = argv.get(i + 1);
        match a.as_str() {
            "-arch" => {
                if let Some(v) = next {
                    arch = Some(v.clone());
                    out.push("-arch".into());
                    out.push(v.clone());
                    i += 2;
                    continue;
                }
            }
            "-isysroot" => {
                if let Some(v) = next {
                    out.push("-syslibroot".into());
                    out.push(v.clone());
                    i += 2;
                    continue;
                }
            }
            "-filelist" => {
                if let Some(path) = next {
                    if let Ok(content) = std::fs::read_to_string(path) {
                        for line in content.lines() {
                            let line = line.trim().trim_matches('"');
                            if !line.is_empty() {
                                out.push(line.to_string());
                            }
                        }
                    }
                    i += 2;
                    continue;
                }
            }
            "-Xlinker" => {
                // `-Xlinker -rpath -Xlinker path` style: forward the payload.
                if let Some(v) = next {
                    out.push(v.clone());
                    i += 2;
                    continue;
                }
            }
            "-Wl," => {
                i += 1;
            }
            "-x" => {
                i += 2; // consume language arg
                continue;
            }
            "-target" => {
                if let Some(v) = next {
                    if platform_version.is_none() {
                        platform_version = triple_platform(v).map(|(p, ver)| (p.to_string(), ver.to_string()));
                    }
                    if arch.is_none() {
                        arch = Some(v.split('-').next().unwrap_or("arm64").to_string());
                    }
                    i += 2;
                    continue;
                }
            }
            _ => {
                if let Some(v) = a.strip_prefix("--target=") {
                    if platform_version.is_none() {
                        platform_version = triple_platform(v).map(|(p, ver)| (p.to_string(), ver.to_string()));
                    }
                    if arch.is_none() {
                        arch = Some(v.split('-').next().unwrap_or("arm64").to_string());
                    }
                    i += 1;
                    continue;
                }
                if a.starts_with("-m") && a.contains("-version-min=") {
                    if let Some((p, v)) = deployment_from_flag(a) {
                        platform_version = Some((p.to_string(), v.to_string()));
                    }
                    i += 1;
                    continue;
                }
                if let Some(rest) = a.strip_prefix("-Wl,") {
                    for part in rest.split(',') {
                        if !part.is_empty() {
                            out.push(part.to_string());
                        }
                    }
                    i += 1;
                    continue;
                }
                // clang driver flag: expand what the driver would link.
                if a == "-fobjc-link-runtime" {
                    out.push("-lobjc".into());
                    out.push("-framework".into());
                    out.push("Foundation".into());
                    out.push("-framework".into());
                    out.push("CoreFoundation".into());
                    i += 1;
                    continue;
                }
                // clang-only flags to drop (link mode)
                if a.starts_with("-f")
                    && a != "-flat_namespace"
                    && !a.starts_with("-force_load")
                    && !a.starts_with("-framework")
                {
                    i += 1;
                    continue;
                }
                if a.starts_with("-W") || a.starts_with("-D") || a.starts_with("-std=") {
                    i += 1;
                    continue;
                }
                if a == "-g" || a == "-O" || a.starts_with("-O") && a.len() <= 3 {
                    i += 1;
                    continue;
                }
                if a == "-I" || a == "-isystem" || a == "-include" || a == "-idirafter" || a == "-imacros" {
                    i += 2;
                    continue;
                }
                if a.starts_with("-I") || a.starts_with("-isystem") {
                    i += 1;
                    continue;
                }
                out.push(a.clone());
                i += 1;
            }
        }
    }
    if let Some(arch) = arch {
        if !out.iter().any(|x| x == "-arch") {
            out.push("-arch".into());
            out.push(arch);
        }
    }
    if let Some((plat, ver)) = platform_version {
        if !out.iter().any(|x| x == "-platform_version") {
            out.push("-platform_version".into());
            out.push(plat);
            out.push(ver.clone());
            out.push(ver);
        }
    }
    // Apple's ld implicitly links libSystem for executable/dylib/bundle
    // links; ld64.lld does not. Add it unless relocatable or already present.
    let relocatable = out.iter().any(|x| x == "-r");
    let has_lsystem = out.iter().any(|x| x == "-lSystem");
    if !relocatable && !has_lsystem && out.iter().any(|x| x == "-platform_version" || x == "-syslibroot") {
        out.push("-lSystem".into());
    }
    out
}

fn ld_mode(argv: &[String]) -> ! {
    let translated = translate_link(argv);
    debug_link(&translated);
    exec(&ld64_program(), &translated);
}

fn debug_link(translated: &[String]) {
    if env::var_os("TOOLCHAIN_SHIM_DEBUG").is_some() {
        eprintln!("toolchain-shim: exec {} {}", ld64_program(), translated.join(" "));
    }
}

// ---------- clang modes ----------

fn clang_mode(name: &str, argv: &[String]) -> ! {
    if is_link_invocation(argv) {
        let translated = translate_link(argv);
        debug_link(&translated);
        exec(&ld64_program(), &translated);
    }
    // Compile mode: drop `-arch`, inject `--target=...`.
    let mut out: Vec<String> = Vec::new();
    let mut arch: Option<String> = None;
    let mut deployment: Option<(String, String)> = None;
    let mut has_target = false;
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        if a == "-arch" {
            if let Some(v) = argv.get(i + 1) {
                arch = Some(v.clone());
            }
            i += 2;
            continue;
        }
        if a.starts_with("--target=") {
            has_target = true;
        }
        if a == "-target" {
            has_target = true;
        }
        if a.starts_with("-m") && a.contains("-version-min=") {
            if let Some((p, v)) = deployment_from_flag(a) {
                deployment = Some((p, v.to_string()));
            }
        }
        // Drop flags Linux clang rejects for Apple targets.
        if a == "-ivfsstatcache" {
            i += 2;
            continue;
        }
        out.push(a.clone());
        i += 1;
    }
    if !has_target {
        let arch = arch.unwrap_or_else(|| "arm64".to_string());
        let (plat, ver) = deployment.unwrap_or_else(|| ("ios".to_string(), "12.0".to_string()));
        out.insert(0, format!("--target={arch}-apple-{plat}{ver}"));
    }
    let program = clang_program(name.contains("++"));
    exec(&program, &out);
}

// ---------- libtool ----------

fn libtool_mode(argv: &[String]) -> ! {
    let mut output: Option<String> = None;
    let mut dynamic = false;
    let mut arch_only: Option<String> = None;
    let mut inputs: Vec<String> = Vec::new();
    let mut extra_ld: Vec<String> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        match a.as_str() {
            "-o" => {
                output = argv.get(i + 1).cloned();
                i += 2;
            }
            "-static" => i += 1,
            "-dynamic" | "-dynamiclib" => {
                dynamic = true;
                i += 1;
            }
            "-arch_only" => {
                arch_only = argv.get(i + 1).cloned();
                i += 2;
            }
            "-install_name" => {
                if let Some(v) = argv.get(i + 1) {
                    extra_ld.push("-install_name".into());
                    extra_ld.push(v.clone());
                }
                i += 2;
            }
            "-framework" | "-l" | "-L" | "-F" => {
                if let Some(v) = argv.get(i + 1) {
                    extra_ld.push(a.clone());
                    extra_ld.push(v.clone());
                }
                i += 2;
            }
            _ => {
                if a.starts_with('-') {
                    eprintln!("libtool shim: unsupported flag {a}");
                    exit(1);
                }
                inputs.push(a.clone());
                i += 1;
            }
        }
    }
    let Some(out) = output else {
        eprintln!("libtool shim: missing -o");
        exit(1);
    };
    if dynamic {
        let mut ld: Vec<String> = Vec::new();
        if let Some(arch) = arch_only {
            ld.push("-arch".into());
            ld.push(arch);
        }
        ld.push("-dylib".into());
        ld.push("-o".into());
        ld.push(out);
        ld.extend(inputs);
        ld.extend(extra_ld);
        exec(&ld64_program(), &ld);
    } else {
        let mut ar: Vec<String> = vec!["rcs".into(), out];
        ar.extend(inputs);
        exec(&resolve(&["llvm-ar"]), &ar);
    }
}

// ---------- plutil ----------

fn infer_value(s: &str) -> plist::Value {
    match s {
        "true" | "YES" | "yes" => plist::Value::Boolean(true),
        "false" | "NO" | "no" => plist::Value::Boolean(false),
        _ => {
            if let Ok(v) = s.parse::<i64>() {
                plist::Value::Integer(v.into())
            } else if let Ok(v) = s.parse::<f64>() {
                plist::Value::Real(v)
            } else {
                plist::Value::String(s.to_string())
            }
        }
    }
}

fn plutil_mode(argv: &[String]) -> ! {
    let mut convert: Option<String> = None;
    let mut output: Option<String> = None;
    let mut lint = false;
    let mut print = false;
    let mut input: Option<String> = None;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "-convert" => {
                convert = argv.get(i + 1).cloned();
                i += 2;
            }
            "-o" => {
                output = argv.get(i + 1).cloned();
                i += 2;
            }
            "-lint" => {
                lint = true;
                i += 1;
            }
            "-p" => {
                print = true;
                i += 1;
            }
            "-v" | "-s" | "-e" => {
                i += if argv[i] == "-e" { 2 } else { 1 };
            }
            other => {
                if other.starts_with('-') && other != "-" {
                    eprintln!("plutil shim: unsupported flag {other}");
                    exit(1);
                }
                input = Some(other.to_string());
                i += 1;
            }
        }
    }
    let read_value = |input: &Option<String>| -> Result<plist::Value, String> {
        match input {
            Some(p) if p != "-" => {
                let f = std::fs::File::open(p).map_err(|e| format!("open {p}: {e}"))?;
                plist::Value::from_reader(std::io::BufReader::new(f)).map_err(|e| e.to_string())
            }
            _ => {
                let mut buf = Vec::new();
                std::io::stdin().read_to_end(&mut buf).map_err(|e| e.to_string())?;
                plist::Value::from_reader(std::io::Cursor::new(buf)).map_err(|e| e.to_string())
            }
        }
    };

    if lint {
        match &input {
            Some(p) => match read_value(&input) {
                Ok(_) => {
                    println!("{p}: OK");
                    exit(0);
                }
                Err(e) => {
                    eprintln!("{p}: {e}");
                    exit(1);
                }
            },
            None => fail_plutil("lint needs a file"),
        }
    }
    let value = match read_value(&input) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("plutil: {e}");
            exit(1);
        }
    };
    if print {
        println!("{value:?}");
        exit(0);
    }
    let fmt = convert.unwrap_or_else(|| "xml1".to_string());
    let mut bytes: Vec<u8> = Vec::new();
    let res = match fmt.as_str() {
        "xml1" => value.to_writer_xml(&mut bytes),
        "binary1" => value.to_writer_binary(&mut bytes),
        other => {
            eprintln!("plutil shim: unsupported format {other}");
            exit(1);
        }
    };
    if let Err(e) = res {
        eprintln!("plutil: {e}");
        exit(1);
    }
    match &output {
        Some(p) => {
            if let Err(e) = std::fs::write(p, &bytes) {
                eprintln!("plutil: write {p}: {e}");
                exit(1);
            }
        }
        None => match &input {
            Some(p) if p != "-" => {
                if let Err(e) = std::fs::write(p, &bytes) {
                    eprintln!("plutil: write {p}: {e}");
                    exit(1);
                }
            }
            _ => {
                let _ = std::io::stdout().write_all(&bytes);
            }
        },
    }
    exit(0);
}

fn fail_plutil(msg: &str) -> ! {
    eprintln!("plutil shim: {msg}");
    exit(1);
}

// ---------- PlistBuddy subset ----------

fn plistbuddy_mode(argv: &[String]) -> ! {
    let mut commands: Vec<String> = Vec::new();
    let mut file: Option<String> = None;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "-c" => {
                if let Some(c) = argv.get(i + 1) {
                    commands.push(c.clone());
                }
                i += 2;
            }
            "-x" => i += 1,
            other => {
                file = Some(other.to_string());
                i += 1;
            }
        }
    }
    let Some(path) = file else {
        eprintln!("PlistBuddy shim: missing file argument");
        exit(1);
    };
    let mut value = match std::fs::File::open(&path) {
        Ok(f) => match plist::Value::from_reader(std::io::BufReader::new(f)) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("PlistBuddy: {e}");
                exit(1);
            }
        },
        Err(e) => {
            eprintln!("PlistBuddy: open {path}: {e}");
            exit(1);
        }
    };
    for cmd in &commands {
        let tokens: Vec<&str> = cmd.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        match tokens[0] {
            "Print" => {
                println!("{value:?}");
            }
            "Set" if tokens.len() >= 3 => {
                let keys: Vec<&str> = tokens[1].trim_start_matches(':').split(':').filter(|s| !s.is_empty()).collect();
                let v = infer_value(&tokens[2..].join(" "));
                set_path(&mut value, &keys, v);
            }
            "Add" if tokens.len() >= 3 => {
                let keys: Vec<&str> = tokens[1].trim_start_matches(':').split(':').filter(|s| !s.is_empty()).collect();
                let v = infer_value(&tokens[2..].join(" "));
                set_path(&mut value, &keys, v);
            }
            "Delete" if tokens.len() >= 2 => {
                let keys: Vec<&str> = tokens[1].trim_start_matches(':').split(':').filter(|s| !s.is_empty()).collect();
                delete_path(&mut value, &keys);
            }
            other => {
                eprintln!("PlistBuddy shim: unsupported command {other}");
                exit(1);
            }
        }
    }
    let mut bytes: Vec<u8> = Vec::new();
    if value.to_writer_xml(&mut bytes).is_ok() {
        if let Err(e) = std::fs::write(&path, &bytes) {
            eprintln!("PlistBuddy: write {path}: {e}");
            exit(1);
        }
    }
    exit(0);
}

fn set_path(value: &mut plist::Value, keys: &[&str], new_val: plist::Value) {
    if keys.is_empty() {
        *value = new_val;
        return;
    }
    if !matches!(value, plist::Value::Dictionary(_)) {
        *value = plist::Value::Dictionary(Default::default());
    }
    let dict = value.as_dictionary_mut().unwrap();
    if keys.len() == 1 {
        dict.insert(keys[0].to_string(), new_val);
    } else {
        if !dict.contains_key(keys[0]) {
            dict.insert(
                keys[0].to_string(),
                plist::Value::Dictionary(Default::default()),
            );
        }
        let entry = dict.get_mut(keys[0]).unwrap();
        set_path(entry, &keys[1..], new_val);
    }
}

fn delete_path(value: &mut plist::Value, keys: &[&str]) {
    if keys.is_empty() || value.as_dictionary_mut().is_none() {
        return;
    }
    let dict = value.as_dictionary_mut().unwrap();
    if keys.len() == 1 {
        dict.remove(keys[0]);
    } else if let Some(entry) = dict.get_mut(keys[0]) {
        delete_path(entry, &keys[1..]);
    }
}

// ---------- dispatch ----------

fn stub(name: &str) -> ! {
    eprintln!("error: {name}: not implemented in the Linux shim toolchain (stub)");
    exit(1);
}

fn main() {
    let name = tool_name();
    let argv = args();
    match name.as_str() {
        "clang" | "clang++" | "cc" | "c++" | "gcc" | "g++" | "cf" => clang_mode(&name, &argv),
        "ld" => ld_mode(&argv),
        "libtool" => libtool_mode(&argv),
        "lipo" => exec(&resolve(&["llvm-lipo"]), &argv),
        "dsymutil" => exec(&resolve(&["llvm-dsymutil", "dsymutil"]), &argv),
        "strip" => exec(&resolve(&["llvm-strip"]), &argv),
        "nmedit" => exec(&resolve(&["llvm-nmedit"]), &argv),
        "ranlib" => exec(&resolve(&["llvm-ranlib"]), &argv),
        "plutil" => plutil_mode(&argv),
        "PlistBuddy" => plistbuddy_mode(&argv),
        "actool" | "ibtool" | "codesign" | "swiftc" | "swift" => stub(&name),
        _ => {
            eprintln!("toolchain-shim: unknown tool name '{name}' (invoke via a tool-named symlink)");
            exit(1);
        }
    }
}
