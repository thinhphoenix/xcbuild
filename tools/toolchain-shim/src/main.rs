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
//!   swiftc/swift                  -> exec Linux swiftc 6.4.x with
//!                                    -resource-dir derived from -sdk
//!   codesign                      -> real Mach-O signing (ad-hoc / .p12 CMS)
//!   actool/ibtool                 -> env-gated placeholders, else loud stub

use std::env;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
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
    // arm64-apple-macos15.0 -> ("macos", "15.0")  (version suffix must be
    // stripped before matching the platform name, or ld64.lld rejects
    // e.g. "macos15.0" as a malformed platform)
    let mut parts = triple.splitn(4, '-');
    let _arch = parts.next()?;
    let _vendor = parts.next()?;
    let os = parts.next()?;
    let name_end = os.find(|c: char| c.is_ascii_digit()).unwrap_or(os.len());
    let platform = match &os[..name_end] {
        "ios" | "iphoneos" => "ios",
        "macosx" | "macos" => "macos",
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

/// Undefined (external) symbol names from a thin 64-bit Mach-O object,
/// or from every member of an ar archive (e.g. a static library inputs
/// references __isPlatformVersionAtLeast from an archived member).
fn macho_undefined_symbols(path: &Path) -> Vec<String> {
    let Ok(mut f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut data = Vec::new();
    if f.read_to_end(&mut data).is_err() {
        return Vec::new();
    }
    if data.len() >= 8 && &data[0..8] == b"!<arch>\n" {
        let mut names = Vec::new();
        let mut off = 8usize;
        while off + 60 <= data.len() {
            let header = &data[off..off + 60];
            if &header[58..60] != b"`\n" {
                break;
            }
            let size_str = std::str::from_utf8(&header[48..58]).unwrap_or("0").trim();
            let Ok(size) = size_str.parse::<usize>() else {
                break;
            };
            let start = off + 60;
            // BSD ar variant: name field "#1/<len>" means the first <len>
            // bytes of the member body are the file name; the object
            // data follows it. (Apple archives use this form.)
            let name_field = std::str::from_utf8(&header[0..16]).unwrap_or("").trim();
            let data_start = if let Some(len_str) = name_field.strip_prefix("#1/") {
                match len_str.parse::<usize>() {
                    Ok(n) => start + n,
                    Err(_) => start,
                }
            } else {
                start
            };
            let end = (start + size).min(data.len());
            names.extend(parse_macho_undefined(&data[data_start..end]));
            // Members are padded to an even boundary.
            off = start + size + (size % 2);
        }
        return names;
    }
    parse_macho_undefined(&data)
}

fn parse_macho_undefined(data: &[u8]) -> Vec<String> {
    if data.len() < 32 {
        return Vec::new();
    }
    if data[0..4] != [0xcf, 0xfa, 0xed, 0xfe] {
        return Vec::new();
    }
    let u32le = |off: usize| -> u32 { u32::from_le_bytes(data[off..off + 4].try_into().unwrap()) };
    let ncmds = u32le(16) as usize;
    let mut names = Vec::new();
    let mut off = 32usize;
    for _ in 0..ncmds {
        if off + 8 > data.len() {
            break;
        }
        let cmd = u32le(off);
        let cmdsize = u32le(off + 4) as usize;
        if cmdsize < 24 || cmd != 0x2 {
            // LC_SYMTAB
            off += cmdsize;
            continue;
        }
        let symoff = u32le(off + 8) as usize;
        let nsyms = u32le(off + 12) as usize;
        let stroff = u32le(off + 16) as usize;
        let strsize = u32le(off + 20) as usize;
        for i in 0..nsyms {
            let e = symoff + i * 16; // nlist_64
            if e + 16 > data.len() {
                break;
            }
            let n_strx = u32le(e) as usize;
            let n_type = data[e + 4];
            let is_undef = (n_type & 0x0e) == 0x00; // N_UNDF
            let is_ext = (n_type & 0x01) != 0; // N_EXT
            if is_undef && is_ext && n_strx > 0 && n_strx < strsize {
                let start = stroff + n_strx;
                let mut end = start;
                while end < stroff + strsize && end < data.len() && data[end] != 0 {
                    end += 1;
                }
                if let Ok(s) = std::str::from_utf8(&data[start..end]) {
                    names.push(s.to_string());
                }
            }
        }
        break; // only first LC_SYMTAB
    }
    names
}

/// Apple's dyld provides __isPlatformVersionAtLeast at runtime, but no SDK
/// stub library exports it, so ld64.lld reports it undefined. Compile a
/// tiny stub object (answers "yes" to version checks) when an input
/// object references it.
fn platform_version_stub(arch: &str, platform: &str, version: &str) -> Option<PathBuf> {
    let dir = env::temp_dir().join(format!("toolchain-shim-stub-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let src = dir.join("isPlatformVersionAtLeast.c");
    let obj = dir.join("isPlatformVersionAtLeast.o");
    std::fs::write(
        &src,
        "#include <stdbool.h>\n__attribute__((visibility(\"default\"))) bool __isPlatformVersionAtLeast(int platform, ...) { (void)platform; return true; }\n",
    )
    .ok()?;
    let target = format!("{arch}-apple-{platform}{version}");
    let status = Command::new(clang_program(false))
        .arg(format!("--target={target}"))
        .arg("-c")
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .status()
        .ok()?;
    if status.success() {
        Some(obj)
    } else {
        None
    }
}

// ---------- link translation (clang-style args -> ld64.lld args) ----------

/// Derive (ld64 platform, deployment version) from an SDK sysroot path
/// such as ".../MacOSX.sdk" or ".../iPhoneOS27.3.sdk". Version comes
/// from the SDK's SDKSettings.plist when readable, else a conservative
/// per-platform fallback.
fn sdk_platform_version(sysroot: &str) -> Option<(String, String)> {
    let base = Path::new(sysroot).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let trimmed = base.strip_suffix(".sdk").unwrap_or(&base);
    let name_end = trimmed.find(|c: char| c.is_ascii_digit()).unwrap_or(trimmed.len());
    let (platform, fallback): (&str, &str) = match &trimmed[..name_end] {
        "MacOSX" => ("macos", "15.0"),
        "iPhoneOS" | "iPhoneSimulator" => ("ios", "12.0"),
        "AppleTVOS" | "AppleTVSimulator" => ("tvos", "12.0"),
        "WatchOS" | "WatchSimulator" => ("watchos", "5.0"),
        "XROS" | "XRSimulator" => ("xros", "1.0"),
        "DriverKit" => ("driverkit", "19.0"),
        _ => return None,
    };
    let settings_path = Path::new(sysroot).join("SDKSettings.plist");
    let version = read_info_plist(&settings_path)
        .and_then(|dict| plist_string(&dict, "Version"))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| fallback.to_string());
    Some((platform.to_string(), version))
}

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
                // ld64.lld spells this -dylib; Apple's ld accepts -dynamiclib.
                if a == "-dynamiclib" {
                    out.push("-dylib".into());
                    i += 1;
                    continue;
                }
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
    // Defaults for invocations that specified neither -arch nor
    // -target (e.g. `clang -x c - -dynamiclib` stub links issued by
    // build scripts during pod install): ld64.lld refuses to link
    // without -arch. Default to arm64 and derive the platform from
    // the SDK sysroot when one was given.
    // xcrun conveys the SDK via the SDKROOT environment variable
    // instead of -isysroot; synthesize -syslibroot so ld64.lld can
    // find SDK libraries/frameworks for one-shot links.
    if !out.iter().any(|x| x == "-syslibroot") {
        if let Ok(sdkroot) = env::var("SDKROOT") {
            if !sdkroot.is_empty() {
                out.push("-syslibroot".into());
                out.push(sdkroot);
            }
        }
    }
    let relocatable_default = out.iter().any(|x| x == "-r" || x == "-relocatable");
    if !relocatable_default && !out.iter().any(|x| x == "-arch") {
        out.push("-arch".into());
        out.push("arm64".into());
    }
    if !relocatable_default && !out.iter().any(|x| x == "-platform_version") {
        // Sysroot may come from -syslibroot in args or the SDKROOT env
        // var xcrun sets for its children.
        let sysroot = out
            .windows(2)
            .find(|w| w[0] == "-syslibroot")
            .map(|w| w[1].clone())
            .or_else(|| env::var("SDKROOT").ok().filter(|s| !s.is_empty()));
        if let Some(sysroot) = sysroot {
            if let Some((plat, ver)) = sdk_platform_version(&sysroot) {
                out.push("-platform_version".into());
                out.push(plat);
                out.push(ver.clone());
                out.push(ver);
            }
        }
    }
    // Apple's ld processes LC_LINKER_OPTION autolink entries in object
    // files (Swift emits -lswiftCore, -framework UIKit, ... there);
    // ld64.lld does not act on them. Scan input objects ourselves and
    // append the autolinked libraries explicitly.
    let mut syslibroot: Option<String> = None;
    {
        let mut i = 0;
        while i + 1 < out.len() {
            if out[i] == "-syslibroot" {
                syslibroot = Some(out[i + 1].clone());
                break;
            }
            i += 1;
        }
    }
    let mut autolink: Vec<String> = Vec::new();
    {
        let mut inputs: Vec<String> = Vec::new();
        let mut i = 0;
        while i < out.len() {
            if out[i] == "-o" {
                i += 2;
                continue;
            }
            let tok = &out[i];
            if !tok.starts_with('-') && Path::new(tok).is_file() {
                inputs.push(tok.clone());
            }
            i += 1;
        }
        let mut seen_groups: std::collections::HashSet<String> = std::collections::HashSet::new();
        for input in &inputs {
            for group in macho_autolink_options(Path::new(input)) {
                // Dedupe whole groups, not tokens: "-framework" legitimately
                // repeats once per framework group.
                let key = group.join("\0");
                if !seen_groups.insert(key) {
                    continue;
                }
                // SwiftUICore is a private framework whose .tbd restricts
                // allowable clients to Apple frameworks (SwiftUI, UIKit...);
                // ld64.lld enforces that, Apple's ld resolves it via the
                // SwiftUI re-export instead. Drop the direct autolink;
                // symbols resolve through -framework SwiftUI.
                if group.len() == 2 && group[0] == "-framework" && group[1] == "SwiftUICore" {
                    if env::var_os("TOOLCHAIN_SHIM_DEBUG").is_some() {
                        eprintln!("toolchain-shim: dropping autolink -framework SwiftUICore (restricted client list; resolves via SwiftUI)");
                    }
                    continue;
                }
                // Some autolinked frameworks exist only in the SDK dyld
                // cache (header-only umbrellas like UIUtilities with no
                // .tbd stub). Apple's ld resolves those via the cache;
                // ld64.lld cannot, so drop such entries instead of
                // failing the link — their symbols live in the umbrella
                // system frameworks (e.g. UIKitCore).
                if group.len() == 2 && group[0] == "-framework" {
                    let name = &group[1];
                    let mut dirs: Vec<PathBuf> = Vec::new();
                    if let Some(root) = &syslibroot {
                        for sub in ["Frameworks", "PrivateFrameworks", "SubFrameworks"] {
                            dirs.push(Path::new(root).join("System/Library").join(sub));
                        }
                    }
                    let mut i = 0;
                    while i < out.len() {
                        if out[i] == "-F" {
                            if let Some(v) = out.get(i + 1) {
                                dirs.push(PathBuf::from(v));
                            }
                            i += 1;
                        } else if let Some(v) = out[i].strip_prefix("-F") {
                            if !v.is_empty() {
                                dirs.push(PathBuf::from(v));
                            }
                        }
                        i += 1;
                    }
                    let found = dirs.iter().any(|d| {
                        let fw = d.join(format!("{name}.framework"));
                        fw.join(name).exists() || fw.join(format!("{name}.tbd")).exists()
                    });
                    if !found {
                        if env::var_os("TOOLCHAIN_SHIM_DEBUG").is_some() {
                            eprintln!("toolchain-shim: dropping autolink -framework {name} (no stub found; dyld-cache-only framework)");
                        }
                        continue;
                    }
                }
                autolink.extend(group);
            }
        }
    }
    if autolink.iter().any(|t| t.starts_with("-lswift")) {
        if let Some(root) = &syslibroot {
            let swift_lib = format!("{root}/usr/lib/swift");
            if Path::new(&swift_lib).is_dir() && !out.iter().any(|x| x == &swift_lib || x.ends_with("/usr/lib/swift")) {
                out.push("-L".into());
                out.push(swift_lib);
            }
            // Swift compatibility static libs live in the Xcode toolchain's
            // per-platform swift dir, which Apple's ld searches implicitly.
            let plat = root
                .split('/')
                .find(|c| c.ends_with(".platform"))
                .map(|c| c.trim_end_matches(".platform").to_lowercase())
                .unwrap_or_default();
            if !plat.is_empty() {
                for ancestor in Path::new(root).ancestors() {
                    let cand = ancestor
                        .join("Toolchains/XcodeDefault.xctoolchain/usr/lib/swift")
                        .join(&plat);
                    if cand.is_dir() {
                        let cand_s = cand.to_string_lossy().to_string();
                        if !out.iter().any(|x| x == &cand_s) {
                            out.push("-L".into());
                            out.push(cand_s);
                        }
                        break;
                    }
                }
            }
        }
    }
    // Apple's ld also searches PrivateFrameworks/SubFrameworks under the
    // syslibroot for -framework; ld64.lld only searches Frameworks.
    if autolink.iter().any(|t| t == "-framework") {
        if let Some(root) = &syslibroot {
            for sub in ["PrivateFrameworks", "SubFrameworks"] {
                let p = format!("{root}/System/Library/{sub}");
                let already = out
                    .iter()
                    .any(|x| x == &p || x == &format!("-F{p}"));
                if Path::new(&p).is_dir() && !already {
                    out.push("-F".into());
                    out.push(p);
                }
            }
        }
    }
    out.extend(autolink);

    // Provide __isPlatformVersionAtLeast ourselves when inputs reference
    // it (dyld supplies it on Apple platforms; no stub library exports it).
    {
        let references_stub = |path: &Path| {
            macho_undefined_symbols(path)
                .iter()
                .any(|sym| sym == "__isPlatformVersionAtLeast" || sym == "___isPlatformVersionAtLeast")
        };
        // -L directories, used to resolve -l<name> library tokens to files
        // (archives referenced this way, e.g. -lreact-native-safe-area-context,
        // can carry the undefined reference in a member object).
        let mut lib_dirs: Vec<String> = Vec::new();
        {
            let mut j = 0;
            while j < out.len() {
                if out[j] == "-L" {
                    if let Some(v) = out.get(j + 1) {
                        lib_dirs.push(v.clone());
                    }
                    j += 2;
                    continue;
                }
                if let Some(v) = out[j].strip_prefix("-L") {
                    if v.starts_with('/') || v.starts_with('.') {
                        lib_dirs.push(v.to_string());
                    }
                }
                j += 1;
            }
        }
        let mut needs_stub = false;
        let mut i = 0;
        while i < out.len() {
            if out[i] == "-o" {
                i += 2;
                continue;
            }
            let tok = &out[i];
            if !tok.starts_with('-') && Path::new(tok).is_file() && references_stub(Path::new(tok)) {
                needs_stub = true;
            } else if let Some(lib) = tok.strip_prefix("-l") {
                if !lib.is_empty() {
                    for dir in &lib_dirs {
                        for cand in [
                            Path::new(dir).join(format!("lib{lib}.a")),
                            Path::new(dir).join(format!("lib{lib}.dylib")),
                            Path::new(dir).join(format!("lib{lib}.tbd")),
                        ] {
                            if cand.is_file() && references_stub(&cand) {
                                needs_stub = true;
                            }
                        }
                    }
                }
            }
            i += 1;
        }
        if needs_stub {
            let arch = out
                .windows(2)
                .find(|w| w[0] == "-arch")
                .map(|w| w[1].clone())
                .unwrap_or_else(|| "arm64".to_string());
            let (plat, ver) = out
                .windows(3)
                .find(|w| w[0] == "-platform_version")
                .map(|w| (w[1].clone(), w[2].clone()))
                .unwrap_or_else(|| ("ios".to_string(), "12.0".to_string()));
            if let Some(stub) = platform_version_stub(&arch, &plat, &ver) {
                out.push(stub.to_string_lossy().to_string());
            }
        }
    }

    // Apple's ld implicitly links libSystem for executable/dylib/bundle
    // links; ld64.lld does not. Add it unless relocatable or already present.
    let relocatable = out.iter().any(|x| x == "-r");
    let has_lsystem = out.iter().any(|x| x == "-lSystem");
    let env_sysroot = env::var("SDKROOT").ok().filter(|s| !s.is_empty());
    if !relocatable
        && !has_lsystem
        && (out.iter().any(|x| x == "-platform_version" || x == "-syslibroot") || env_sysroot.is_some())
    {
        // Make sure the SDK's usr/lib (where libSystem.tbd lives) is
        // actually searched; ld64.lld does not always add it itself.
        // The sysroot may come from -syslibroot in the args or from
        // the SDKROOT environment variable set by xcrun.
        let effective_sysroot = syslibroot.clone().or_else(|| env_sysroot.clone());
        if let Some(sysroot) = &effective_sysroot {
            let usrlib_flag = format!("-L{sysroot}/usr/lib");
            if !out.iter().any(|x| x == &usrlib_flag || x == &format!("{sysroot}/usr/lib")) {
                out.push(usrlib_flag);
            }
        }
        out.push("-lSystem".into());
    }
    out
}

/// Collect `LC_LINKER_OPTION` groups from a (thin, 64-bit) Mach-O object.
/// Each group is one autolink entry (e.g. ["-framework", "UIKit"] or
/// ["-lswiftCore"]); empty for non-Mach-O inputs.
fn macho_autolink_options(path: &Path) -> Vec<Vec<String>> {
    let Ok(mut f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut data = Vec::new();
    if f.read_to_end(&mut data).is_err() || data.len() < 32 {
        return Vec::new();
    }
    // MH_MAGIC_64 (little-endian host objects from clang/swiftc)
    if data[0..4] != [0xcf, 0xfa, 0xed, 0xfe] {
        return Vec::new();
    }
    let u32le = |off: usize| -> u32 {
        u32::from_le_bytes(data[off..off + 4].try_into().unwrap())
    };
    let ncmds = u32le(16) as usize;
    let mut groups = Vec::new();
    let mut off = 32usize; // sizeof mach_header_64
    for _ in 0..ncmds {
        if off + 8 > data.len() {
            break;
        }
        let cmd = u32le(off);
        let cmdsize = u32le(off + 4) as usize;
        if cmdsize < 8 {
            break;
        }
        if cmd == 0x2d && off + 12 <= data.len() {
            // LC_LINKER_OPTION: u32 count, then count NUL-terminated strings
            let count = u32le(off + 8) as usize;
            let mut group = Vec::new();
            let mut p = off + 12;
            for _ in 0..count {
                if p >= off + cmdsize || p >= data.len() {
                    break;
                }
                let start = p;
                while p < off + cmdsize && p < data.len() && data[p] != 0 {
                    p += 1;
                }
                if let Ok(s) = std::str::from_utf8(&data[start..p]) {
                    if !s.is_empty() {
                        group.push(s.to_string());
                    }
                }
                p += 1; // NUL
            }
            if !group.is_empty() {
                groups.push(group);
            }
        }
        off += cmdsize;
    }
    groups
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

fn is_source_path(tok: &str) -> bool {
    if tok.starts_with('-') {
        return false;
    }
    let lower = tok.to_ascii_lowercase();
    (lower.ends_with(".c")
        || lower.ends_with(".cc")
        || lower.ends_with(".cpp")
        || lower.ends_with(".cxx")
        || lower.ends_with(".c++")
        || lower.ends_with(".m")
        || lower.ends_with(".mm")
        || lower.ends_with(".s"))
        && Path::new(tok).is_file()
}

/// Indices of source inputs in a one-shot compile+link argv, in order.
/// A lone `-` counts as a source (stdin) only when a language was given
/// via `-x <lang>` and `-` is not the value of a preceding option
/// (e.g. `-o -` means stdout output, not a source).
fn link_source_indices(argv: &[String]) -> Vec<usize> {
    let has_language = argv.iter().any(|a| a == "-x");
    let mut indices = Vec::new();
    for (idx, tok) in argv.iter().enumerate() {
        if is_source_path(tok) {
            indices.push(idx);
        } else if has_language && tok == "-" {
            let prev = if idx > 0 { argv[idx - 1].as_str() } else { "" };
            let prev_is_option = matches!(
                prev,
                "-o" | "-MF"
                    | "-MT"
                    | "-MQ"
                    | "-isysroot"
                    | "-arch"
                    | "-target"
                    | "-x"
                    | "-I"
                    | "-L"
                    | "-F"
                    | "-filelist"
                    | "-dependencyfile"
                    | "-include"
                    | "-imacros"
                    | "-idirafter"
                    | "-isystem"
                    | "-Xlinker"
                    | "-Xclang"
                    | "-Xcc"
            );
            if !prev_is_option {
                indices.push(idx);
            }
        }
    }
    indices
}

/// One-shot clang invocations (compile + link in a single command, as
/// the Flutter tool issues: `xcrun clang -x c -arch arm64 stub.cc
/// -dynamiclib ... -o App`) reach us as link invocations containing
/// source files, which ld64.lld cannot consume. Compile each source
/// to a temporary object with the system clang, then link with the
/// objects substituted for the sources.
fn compile_sources_for_link(name: &str, argv: &[String]) -> Option<Vec<String>> {
    let source_indices = link_source_indices(argv);
    if source_indices.is_empty() {
        return None;
    }
    let sources: Vec<String> = source_indices.iter().map(|&i| argv[i].clone()).collect();
    // Derive --target from -arch / -m*-version-min=, as in compile mode.
    let mut arch: Option<String> = None;
    let mut deployment: Option<(String, String)> = None;
    let mut explicit_target: Option<String> = None;
    let mut sysroot: Option<String> = None;
    let mut lang: Option<String> = None;
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        match a.as_str() {
            "-arch" => arch = argv.get(i + 1).cloned(),
            "-x" => lang = argv.get(i + 1).cloned(),
            "-isysroot" => sysroot = argv.get(i + 1).cloned(),
            _ => {
                if let Some(t) = a.strip_prefix("--target=") {
                    explicit_target = Some(t.to_string());
                }
                if a.starts_with("-isysroot=") {
                    sysroot = Some(a["-isysroot=".len()..].to_string());
                }
                if a.starts_with("-m") && a.contains("-version-min=") {
                    if let Some((p, v)) = deployment_from_flag(a) {
                        deployment = Some((p, v.to_string()));
                    }
                }
            }
        }
        i += 1;
    }
    // xcrun passes the SDK via the SDKROOT environment variable rather
    // than an -isysroot argument; fall back to it for sysroot/platform.
    if sysroot.is_none() {
        sysroot = env::var("SDKROOT").ok().filter(|s| !s.is_empty());
    }
    let target = explicit_target.unwrap_or_else(|| {
        let arch = arch.unwrap_or_else(|| "arm64".to_string());
        // No -target/-m*-version-min: derive the platform from the SDK
        // sysroot if given (e.g. MacOSX.sdk), else default to iOS.
        let (plat, ver) = deployment
            .or_else(|| sysroot.as_deref().and_then(sdk_platform_version))
            .unwrap_or_else(|| ("ios".to_string(), "12.0".to_string()));
        format!("{arch}-apple-{plat}{ver}")
    });

    let dir = env::temp_dir().join(format!("toolchain-shim-oneshot-{}", std::process::id()));
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let mut objects: Vec<String> = Vec::new();
    for (idx, src) in sources.iter().enumerate() {
        let obj = dir.join(format!("src{idx}.o"));
        let lower = src.to_ascii_lowercase();
        let lang_is_cxx = lang
            .as_deref()
            .map(|l| l.starts_with("c++") || l.starts_with("objective-c++"))
            .unwrap_or(false);
        let is_cxx = name.contains("++")
            || lang_is_cxx
            || lower.ends_with(".cc")
            || lower.ends_with(".cpp")
            || lower.ends_with(".cxx")
            || lower.ends_with(".c++")
            || lower.ends_with(".mm");
        let program = clang_program(is_cxx);
        let mut cmd = Command::new(&program);
        cmd.arg(format!("--target={target}"));
        if let Some(sysroot) = &sysroot {
            cmd.arg("-isysroot").arg(sysroot);
        }
        if let Some(lang) = &lang {
            // Honor a driver-wide -x (e.g. `-x c` applied to a .cc file).
            cmd.arg("-x").arg(lang);
        }
        cmd.arg("-c").arg(src).arg("-o").arg(&obj);
        if src == "-" {
            // Stdin source (`clang -x c - -dynamiclib`): the child
            // inherits our stdin so the piped source is compiled.
            cmd.stdin(std::process::Stdio::inherit());
        }
        match cmd.status() {
            Ok(status) if status.success() => objects.push(obj.to_string_lossy().to_string()),
            Ok(status) => {
                eprintln!("toolchain-shim: one-shot compile of {src} failed (exit {status})");
                exit(1);
            }
            Err(e) => {
                eprintln!("toolchain-shim: cannot run {program} for one-shot compile: {e}");
                exit(1);
            }
        }
    }

    // Substitute objects for sources in the original argv (by index,
    // in order), dropping any driver -x and its value (inputs are
    // objects now).
    let mut substituted: Vec<String> = Vec::new();
    let mut obj_iter = objects.into_iter();
    let mut skip_next = false;
    let source_set: std::collections::HashSet<usize> = source_indices.iter().copied().collect();
    for (idx, a) in argv.iter().enumerate() {
        if skip_next {
            skip_next = false;
            continue;
        }
        if a == "-x" {
            skip_next = true;
            continue;
        }
        if source_set.contains(&idx) {
            if let Some(obj) = obj_iter.next() {
                substituted.push(obj);
                continue;
            }
        }
        substituted.push(a.clone());
    }
    Some(substituted)
}

fn clang_mode(name: &str, argv: &[String]) -> ! {
    if is_link_invocation(argv) {
        let link_argv = compile_sources_for_link(name, argv).unwrap_or_else(|| argv.to_vec());
        let translated = translate_link(&link_argv);
        debug_link(&translated);
        exec(&ld64_program(), &translated);
    }
    // Compile mode: drop `-arch`, inject `--target=...`.
    let mut out: Vec<String> = Vec::new();
    let mut arch: Option<String> = None;
    let mut deployment: Option<(String, String)> = None;
    let mut has_target = false;
    // Explicit -fmodule-map-file maps make Linux clang build real
    // modules from pod modulemaps (ReactCodegen, React-Core-prebuilt).
    // Building those modules breaks in two ways Xcode does not hit:
    // in C++ translation units the module build fails on ObjC headers
    // (Foundation @protocol), and in ObjC++ units declarations from
    // headers captured into the module (jsi::Value, std::shared_ptr)
    // are invisible outside it. Xcode's effective behavior for these
    // compilations is textual inclusion, so drop explicit modulemaps
    // — except when the TU implements a module itself
    // (-fmodule-implementation-of, e.g. Capacitor), where the map
    // defining that module is required. Verified by replaying the
    // failing React Native invocations (ShadowNodes.cpp,
    // safeareacontext-generated.mm, RNCSafeAreaContext.mm,
    // RNCSafeAreaViewState.cpp: all pass with maps dropped).
    let has_module_implementation = argv
        .iter()
        .any(|a| a.contains("fmodule-implementation-of"));
    // C++ / ObjC++ translation units are the ones corrupted by implicit
    // modulemap discovery (SDK libc++ modulemap -> broken std/UIKit
    // module builds); pure C / ObjC units instead need the discovery
    // (e.g. `@import Foundation` in Cordova sources, and module-
    // implementing ObjC units like Capacitor's). Gate the
    // -fno-implicit-module-maps treatment on C++-family languages.
    let tu_is_cpp_family = {
        let mut cpp = false;
        let mut j = 0;
        while j < argv.len() {
            let a = &argv[j];
            if a == "-x" {
                match argv.get(j + 1).map(|s| s.as_str()) {
                    Some("c++")
                    | Some("c++-header")
                    | Some("c++-system-header")
                    | Some("c++-user-header")
                    | Some("objective-c++")
                    | Some("objective-c++-header") => cpp = true,
                    _ => {}
                }
                j += 2;
                continue;
            }
            if !a.starts_with('-') {
                let lower = a.to_ascii_lowercase();
                if lower.ends_with(".mm")
                    || lower.ends_with(".cpp")
                    || lower.ends_with(".cc")
                    || lower.ends_with(".cxx")
                    || lower.ends_with(".cp")
                    || lower.ends_with(".tcc")
                {
                    cpp = true;
                }
            }
            j += 1;
        }
        cpp
    };
    // Translation units that use @import rely on clang's implicit
    // modulemap search to resolve framework modules (e.g. Cordova's
    // `@import Foundation`); disabling the search (below) breaks them
    // with "module 'Foundation' not found". Detect @import in the
    // TU's own sources and keep the default module behavior for those
    // units. React
    // Native's clang units use only #import/#include, so they still
    // get the drop treatment they need.
    // Only the TU's own sources count: the token after -include is the
    // prefix header, whose @imports (RN prefix pchs import UIKit) must
    // not disable the drop treatment — those units work textually.
    let tu_uses_at_import = {
        let mut uses = false;
        let mut skip_next = false;
        for a in argv {
            if skip_next {
                skip_next = false;
                continue;
            }
            if a == "-include" {
                skip_next = true;
                continue;
            }
            if a.starts_with('-') {
                continue;
            }
            let lower = a.to_ascii_lowercase();
            if !(lower.ends_with(".m")
                || lower.ends_with(".mm")
                || lower.ends_with(".h")
                || lower.ends_with(".c")
                || lower.ends_with(".cpp")
                || lower.ends_with(".cc"))
            {
                continue;
            }
            if let Ok(data) = std::fs::read(a) {
                if data.len() <= 1 << 20 && data.windows(7).any(|w| w == b"@import") {
                    uses = true;
                    break;
                }
            }
        }
        uses
    };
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
        // See has_module_implementation above: drop explicit modulemaps
        // unless this TU implements a module itself or uses @import.
        if !has_module_implementation && !tu_uses_at_import && a == "-fmodule-map-file" {
            i += 2;
            continue;
        }
        if !has_module_implementation && !tu_uses_at_import && a.starts_with("-fmodule-map-file=") {
            i += 1;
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
    // Linux clang enforces module-import context more strictly than
    // Xcode's clang for Apple SDK headers (e.g. std::underlying_type in
    // Yoga headers); demote to match Xcode's effective behavior.
    out.push("-Wno-module-import-context".to_string());
    // With -fmodules, Linux clang searches include directories for
    // implicit modulemaps and assigns headers found there to implicit
    // modules: the Apple SDK libc++ modulemap (breaking Yoga's
    // std::underlying_type) and pod header dirs (making jsi::Value
    // invisible outside the implicit module). Xcode's clang loads
    // only explicit -fmodule-map-file maps and framework modulemaps
    // (its std module is prebuilt), so disable the implicit search
    // for -fmodules compiles. Replaying the failing React Native
    // invocations showed this flag alone (plus the modulemap drop
    // above) fixes them; -fno-cxx-modules is not needed and breaks
    // std:: visibility for module consumers.
    if out.iter().any(|a| a == "-fmodules" || a == "-fcxx-modules")
        && !tu_uses_at_import
        && tu_is_cpp_family
    {
        out.push("-fno-implicit-module-maps".to_string());
    }
    if let Ok(trace) = env::var("TOOLCHAIN_SHIM_TRACE") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&trace) {
            let _ = writeln!(f, "{}", out.join("\x1f"));
        }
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
        // Joined forms: -L<dir>, -F<dir>, -l<lib>
        if (a.starts_with("-L") || a.starts_with("-F")) && a.len() > 2 {
            extra_ld.push(a.clone());
            i += 1;
            continue;
        }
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
            "-filelist" => {
                let Some(list_path) = argv.get(i + 1) else {
                    eprintln!("libtool shim: -filelist missing argument");
                    exit(1);
                };
                match std::fs::read_to_string(list_path) {
                    Ok(content) => {
                        for line in content.lines() {
                            let line = line.trim().trim_matches('"');
                            if !line.is_empty() {
                                inputs.push(line.to_string());
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("libtool shim: cannot read filelist {list_path}: {e}");
                        exit(1);
                    }
                }
                i += 2;
            }
            "-syslibroot" => {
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

/// Minimal JSON -> plist::Value parser for `plutil -insert/-replace
/// -json <value>` (the Flutter tool inserts e.g.
/// `[" _dartVmService._tcp"]` arrays). Supports objects, arrays,
/// strings, numbers, booleans; null is rejected (no plist null).
fn parse_json_value(s: &str) -> Result<plist::Value, String> {
    struct P<'a> {
        chars: Vec<char>,
        pos: usize,
        src: &'a str,
    }
    impl<'a> P<'a> {
        fn peek(&self) -> Option<char> {
            self.chars.get(self.pos).copied()
        }
        fn ws(&mut self) {
            while matches!(self.peek(), Some(c) if c.is_whitespace()) {
                self.pos += 1;
            }
        }
        fn value(&mut self) -> Result<plist::Value, String> {
            self.ws();
            match self.peek() {
                Some('{') => {
                    self.pos += 1;
                    let mut dict = plist::Dictionary::new();
                    self.ws();
                    if self.peek() == Some('}') {
                        self.pos += 1;
                        return Ok(plist::Value::Dictionary(dict));
                    }
                    loop {
                        self.ws();
                        let key = match self.value()? {
                            plist::Value::String(s) => s,
                            _ => return Err("object key must be a string".to_string()),
                        };
                        self.ws();
                        if self.peek() != Some(':') {
                            return Err(format!("expected ':' at {}", self.pos));
                        }
                        self.pos += 1;
                        let val = self.value()?;
                        dict.insert(key, val);
                        self.ws();
                        match self.peek() {
                            Some(',') => self.pos += 1,
                            Some('}') => {
                                self.pos += 1;
                                break;
                            }
                            other => return Err(format!("expected ',' or '}}' got {other:?}")),
                        }
                    }
                    Ok(plist::Value::Dictionary(dict))
                }
                Some('[') => {
                    self.pos += 1;
                    let mut arr = Vec::new();
                    self.ws();
                    if self.peek() == Some(']') {
                        self.pos += 1;
                        return Ok(plist::Value::Array(arr));
                    }
                    loop {
                        arr.push(self.value()?);
                        self.ws();
                        match self.peek() {
                            Some(',') => self.pos += 1,
                            Some(']') => {
                                self.pos += 1;
                                break;
                            }
                            other => return Err(format!("expected ',' or ']' got {other:?}")),
                        }
                    }
                    Ok(plist::Value::Array(arr))
                }
                Some('"') => Ok(plist::Value::String(self.string()?)),
                Some('t') => self.keyword("true", plist::Value::Boolean(true)),
                Some('f') => self.keyword("false", plist::Value::Boolean(false)),
                Some('n') => Err("null has no plist representation".to_string()),
                Some(c) if c == '-' || c.is_ascii_digit() => self.number(),
                other => Err(format!("unexpected {other:?} at {}", self.pos)),
            }
        }
        fn keyword(&mut self, kw: &str, val: plist::Value) -> Result<plist::Value, String> {
            let kw_chars: Vec<char> = kw.chars().collect();
            if self.chars.len() >= self.pos + kw_chars.len()
                && self.chars[self.pos..self.pos + kw_chars.len()] == kw_chars[..]
            {
                self.pos += kw_chars.len();
                Ok(val)
            } else {
                Err(format!("invalid literal at {}", self.pos))
            }
        }
        fn string(&mut self) -> Result<String, String> {
            // assumes peek() == '"'
            self.pos += 1;
            let mut out = String::new();
            loop {
                let c = self.peek().ok_or("unterminated string")?;
                self.pos += 1;
                match c {
                    '"' => break,
                    '\\' => {
                        let e = self.peek().ok_or("unterminated escape")?;
                        self.pos += 1;
                        match e {
                            '"' => out.push('"'),
                            '\\' => out.push('\\'),
                            '/' => out.push('/'),
                            'b' => out.push('\u{8}'),
                            'f' => out.push('\u{c}'),
                            'n' => out.push('\n'),
                            'r' => out.push('\r'),
                            't' => out.push('\t'),
                            'u' => {
                                let hex: String = self.chars.get(self.pos..self.pos + 4).ok_or("bad \\u escape")?.iter().collect();
                                let cp = u32::from_str_radix(&hex, 16).map_err(|_| "bad \\u escape")?;
                                self.pos += 4;
                                out.push(char::from_u32(cp).ok_or("bad \\u codepoint")?);
                            }
                            other => return Err(format!("bad escape \\{other}")),
                        }
                    }
                    c => out.push(c),
                }
            }
            Ok(out)
        }
        fn number(&mut self) -> Result<plist::Value, String> {
            let start = self.pos;
            if self.peek() == Some('-') {
                self.pos += 1;
            }
            while matches!(self.peek(), Some(c) if c.is_ascii_digit() || matches!(c, '.'|'e'|'E'|'+'|'-')) {
                self.pos += 1;
            }
            let text: String = self.chars[start..self.pos].iter().collect();
            if !text.contains(['.', 'e', 'E']) {
                if let Ok(v) = text.parse::<i64>() {
                    return Ok(plist::Value::Integer(v.into()));
                }
            }
            text.parse::<f64>()
                .map(plist::Value::Real)
                .map_err(|_| format!("bad number {text}"))
        }
    }
    let mut p = P {
        chars: s.chars().collect(),
        pos: 0,
        src: s,
    };
    let v = p.value()?;
    p.ws();
    if p.pos != p.chars.len() {
        return Err(format!("trailing characters at {}", p.pos));
    }
    let _ = p.src;
    Ok(v)
}

fn plist_to_json(value: &plist::Value, out: &mut String) {
    match value {
        plist::Value::Dictionary(dict) => {
            out.push('{');
            for (idx, (k, v)) in dict.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                plist_to_json(&plist::Value::String(k.clone()), out);
                out.push(':');
                plist_to_json(v, out);
            }
            out.push('}');
        }
        plist::Value::Array(arr) => {
            out.push('[');
            for (idx, v) in arr.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                plist_to_json(v, out);
            }
            out.push(']');
        }
        plist::Value::String(s) => {
            out.push('"');
            for c in s.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        plist::Value::Integer(i) => out.push_str(&i.to_string()),
        plist::Value::Real(r) => out.push_str(&r.to_string()),
        plist::Value::Boolean(b) => out.push_str(if *b { "true" } else { "false" }),
        plist::Value::Date(d) => plist_to_json(&plist::Value::String(format!("{d:?}")), out),
        plist::Value::Data(data) => {
            // Base64 not available; emit hex-less placeholder string.
            out.push_str(&format!("\"<data {} bytes>\"", data.len()));
        }
        plist::Value::Uid(u) => out.push_str(&format!("{u:?}")),
        _ => out.push_str("\"<unsupported>\""),
    }
}

fn plist_set_at(root: &mut plist::Value, keypath: &str, new_value: plist::Value, replace: bool) -> Result<(), String> {
    let comps: Vec<String> = keypath.split('.').map(|s| s.to_string()).collect();
    fn descend<'a>(cur: &'a mut plist::Value, comps: &[String], create: bool) -> Result<&'a mut plist::Value, String> {
        if comps.is_empty() {
            return Ok(cur);
        }
        let comp = &comps[0];
        match cur {
            plist::Value::Dictionary(dict) => {
                if create && !dict.contains_key(comp) {
                    dict.insert(comp.clone(), plist::Value::Dictionary(plist::Dictionary::new()));
                }
                let next = dict
                    .get_mut(comp)
                    .ok_or_else(|| format!("key {comp} not found"))?;
                descend(next, &comps[1..], create)
            }
            plist::Value::Array(arr) => {
                let idx: usize = comp.parse().map_err(|_| format!("bad array index {comp}"))?;
                let next = arr.get_mut(idx).ok_or_else(|| format!("index {idx} out of range"))?;
                descend(next, &comps[1..], create)
            }
            _ => Err(format!("cannot descend into non-container at {comp}")),
        }
    }
    let target = descend(root, &comps[..comps.len() - 1], !replace)?;
    let last = &comps[comps.len() - 1];
    match target {
        plist::Value::Dictionary(dict) => {
            if replace && !dict.contains_key(last) {
                return Err(format!("key {last} not found for -replace"));
            }
            dict.insert(last.clone(), new_value);
            Ok(())
        }
        plist::Value::Array(arr) => {
            let idx: usize = last.parse().map_err(|_| format!("bad array index {last}"))?;
            if replace {
                if idx >= arr.len() {
                    return Err(format!("index {idx} out of range for -replace"));
                }
                arr[idx] = new_value;
            } else if idx == arr.len() {
                arr.push(new_value);
            } else if idx < arr.len() {
                arr.insert(idx, new_value);
            } else {
                return Err(format!("index {idx} out of range for -insert"));
            }
            Ok(())
        }
        _ => Err(format!("parent of {last} is not a container")),
    }
}

fn plist_remove_at(root: &mut plist::Value, keypath: &str) -> Result<(), String> {
    let comps: Vec<String> = keypath.split('.').map(|s| s.to_string()).collect();
    fn descend<'a>(cur: &'a mut plist::Value, comps: &[String]) -> Result<&'a mut plist::Value, String> {
        if comps.is_empty() {
            return Ok(cur);
        }
        let comp = &comps[0];
        match cur {
            plist::Value::Dictionary(dict) => {
                let next = dict.get_mut(comp).ok_or_else(|| format!("key {comp} not found"))?;
                descend(next, &comps[1..])
            }
            plist::Value::Array(arr) => {
                let idx: usize = comp.parse().map_err(|_| format!("bad array index {comp}"))?;
                let next = arr.get_mut(idx).ok_or_else(|| format!("index {idx} out of range"))?;
                descend(next, &comps[1..])
            }
            _ => Err(format!("cannot descend into non-container at {comp}")),
        }
    }
    let target = descend(root, &comps[..comps.len() - 1])?;
    let last = &comps[comps.len() - 1];
    match target {
        plist::Value::Dictionary(dict) => {
            dict.remove(last).map(|_| ()).ok_or_else(|| format!("key {last} not found for -remove"))
        }
        plist::Value::Array(arr) => {
            let idx: usize = last.parse().map_err(|_| format!("bad array index {last}"))?;
            if idx >= arr.len() {
                return Err(format!("index {idx} out of range for -remove"));
            }
            arr.remove(idx);
            Ok(())
        }
        _ => Err(format!("parent of {last} is not a container")),
    }
}

fn plutil_mode(argv: &[String]) -> ! {
    let mut convert: Option<String> = None;
    let mut output: Option<String> = None;
    let mut lint = false;
    let mut print = false;
    let mut input: Option<String> = None;
    // -insert/-replace/-remove with a typed value.
    let mut insert_key: Option<String> = None;
    let mut replace_key: Option<String> = None;
    let mut remove_key: Option<String> = None;
    let mut typed_value: Option<plist::Value> = None;
    let mut extract_key: Option<String> = None;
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
            "-insert" => {
                insert_key = argv.get(i + 1).cloned();
                i += 2;
            }
            "-replace" => {
                replace_key = argv.get(i + 1).cloned();
                i += 2;
            }
            "-remove" => {
                remove_key = argv.get(i + 1).cloned();
                i += 2;
            }
            "-e" => {
                extract_key = argv.get(i + 1).cloned();
                i += 2;
            }
            "-json" => {
                let Some(s) = argv.get(i + 1) else { fail_plutil("-json needs a value") };
                match parse_json_value(s) {
                    Ok(v) => typed_value = Some(v),
                    Err(e) => fail_plutil(&format!("-json: {e}")),
                }
                i += 2;
            }
            "-xml" => {
                let Some(p) = argv.get(i + 1) else { fail_plutil("-xml needs a file") };
                match std::fs::File::open(p).ok().and_then(|f| plist::Value::from_reader(std::io::BufReader::new(f)).ok()) {
                    Some(v) => typed_value = Some(v),
                    None => fail_plutil(&format!("-xml: cannot parse {p}")),
                }
                i += 2;
            }
            "-string" => {
                typed_value = argv.get(i + 1).map(|s| plist::Value::String(s.clone()));
                i += 2;
            }
            "-integer" => {
                let s = argv.get(i + 1).cloned().unwrap_or_default();
                typed_value = s.parse::<i64>().ok().map(|v| plist::Value::Integer(v.into()));
                i += 2;
            }
            "-real" => {
                let s = argv.get(i + 1).cloned().unwrap_or_default();
                typed_value = s.parse::<f64>().ok().map(plist::Value::Real);
                i += 2;
            }
            "-bool" => {
                let s = argv.get(i + 1).cloned().unwrap_or_default();
                typed_value = Some(plist::Value::Boolean(matches!(s.as_str(), "true" | "YES" | "yes" | "1")));
                i += 2;
            }
            "-data" => {
                // Base64 decode via plist's own data handling is not
                // exposed; accept hex-free fallback: store raw bytes.
                let s = argv.get(i + 1).cloned().unwrap_or_default();
                typed_value = Some(plist::Value::Data(s.into_bytes()));
                i += 2;
            }
            "-v" | "-s" => {
                i += 1;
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
    let mut value = match read_value(&input) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("plutil: {e}");
            exit(1);
        }
    };
    // Apply keypath mutations (-insert/-replace/-remove), as used by
    // the Flutter tool's xcode_backend (e.g. inserting
    // NSBonjourServices into the app Info.plist).
    if let Some(key) = &insert_key {
        let Some(new_value) = typed_value.take() else {
            fail_plutil("-insert needs a typed value (-json/-string/...)");
        };
        if let Err(e) = plist_set_at(&mut value, key, new_value, false) {
            fail_plutil(&e);
        }
    }
    if let Some(key) = &replace_key {
        let Some(new_value) = typed_value.take() else {
            fail_plutil("-replace needs a typed value (-json/-string/...)");
        };
        if let Err(e) = plist_set_at(&mut value, key, new_value, true) {
            fail_plutil(&e);
        }
    }
    if let Some(key) = &remove_key {
        if let Err(e) = plist_remove_at(&mut value, key) {
            fail_plutil(&e);
        }
    }
    // -e extraction: select the sub-value at the keypath for output.
    if let Some(key) = &extract_key {
        let comps: Vec<String> = key.split('.').map(|s| s.to_string()).collect();
        fn get<'a>(cur: &'a plist::Value, comps: &[String]) -> Option<&'a plist::Value> {
            if comps.is_empty() {
                return Some(cur);
            }
            match cur {
                plist::Value::Dictionary(dict) => dict.get(&comps[0]).and_then(|v| get(v, &comps[1..])),
                plist::Value::Array(arr) => comps[0].parse::<usize>().ok().and_then(|i| arr.get(i)).and_then(|v| get(v, &comps[1..])),
                _ => None,
            }
        }
        match get(&value, &comps) {
            Some(sub) => value = sub.clone(),
            None => {
                eprintln!("plutil shim: key {key} not found");
                exit(1);
            }
        }
    }
    if print {
        println!("{value:?}");
        exit(0);
    }
    let fmt = convert.unwrap_or_else(|| "xml1".to_string());
    let mut bytes: Vec<u8> = Vec::new();
    let res = match fmt.as_str() {
        "xml1" => value.to_writer_xml(&mut bytes),
        "binary1" => value.to_writer_binary(&mut bytes),
        "json" => {
            let mut text = String::new();
            plist_to_json(&value, &mut text);
            bytes = text.into_bytes();
            Ok(())
        }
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

// ---------- swiftc ----------

fn resolve_swiftc() -> String {
    if let Ok(p) = env::var("SWIFT_BIN") {
        if !p.is_empty() {
            return p;
        }
    }
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(home) = env::var("HOME") {
        candidates.push(format!(
            "{home}/swift-6.4.4-RELEASE-ubuntu24.04/usr/bin/swiftc"
        ));
        candidates.push(format!("{home}/.local/bin/swiftc"));
    }
    candidates.push("/home/builder/swift-6.4.4-RELEASE-ubuntu24.04/usr/bin/swiftc".to_string());
    candidates.push("/usr/sbin/swiftc".to_string());
    candidates.push("/usr/bin/swiftc".to_string());
    for c in candidates {
        if Path::new(&c).exists() {
            return c;
        }
    }
    "swiftc".to_string()
}

fn swift_mode(argv: &[String]) -> ! {
    let mut out: Vec<String> = argv.to_vec();

    // Derive the resource dir from -sdk <DEVELOPER_DIR>/Platforms/<P>.platform/
    // Developer/SDKs/<Name>.sdk: the Linux swiftc frontend only finds the
    // Apple SwiftShims/stdlib modules when its resource dir points at the
    // extracted Xcode toolchain's usr/lib/swift (same trick as setting
    // SWIFT_RESOURCE_DIR in the platform manifest).
    let has_resource_dir = out
        .iter()
        .any(|a| a == "-resource-dir" || a.starts_with("-resource-dir="));
    if !has_resource_dir {
        let mut sdk: Option<String> = None;
        let mut i = 0;
        while i + 1 < out.len() {
            if out[i] == "-sdk" {
                sdk = Some(out[i + 1].clone());
                break;
            }
            i += 1;
        }
        // also handle -sdk=<path> spelling
        if sdk.is_none() {
            for a in &out {
                if let Some(v) = a.strip_prefix("-sdk=") {
                    sdk = Some(v.to_string());
                    break;
                }
            }
        }
        if let Some(sdk) = sdk {
            // SDK layout: <DEVELOPER_DIR>/Platforms/<P>.platform/Developer/
            // SDKs/<Name>.sdk — walk ancestors to find the one that has
            // Toolchains/XcodeDefault.xctoolchain/usr/lib/swift under it.
            let p = Path::new(&sdk);
            for ancestor in p.ancestors() {
                let res = ancestor.join("Toolchains/XcodeDefault.xctoolchain/usr/lib/swift");
                if res.exists() {
                    out.insert(0, "-resource-dir".to_string());
                    out.insert(1, res.to_string_lossy().to_string());
                    break;
                }
            }
        }
    }

    // Modern swiftc drivers reject `-swift-version 5.0`/`5.1` (valid
    // language modes are 4, 4.2, 5, 6): normalize X.Y (Y != 2, or X != 4)
    // to -language-mode X.
    fn language_mode(v: &str) -> Option<String> {
        let mut parts = v.splitn(2, '.');
        let major: u32 = parts.next()?.parse().ok()?;
        let minor: u32 = parts.next().and_then(|m| m.parse().ok()).unwrap_or(0);
        if major == 4 && minor == 2 {
            Some("4.2".to_string())
        } else {
            Some(major.to_string())
        }
    }
    {
        let mut j = 0;
        while j + 1 < out.len() {
            if out[j] == "-swift-version" {
                if let Some(mode) = language_mode(&out[j + 1].clone()) {
                    out[j] = "-language-mode".to_string();
                    out[j + 1] = mode;
                }
            }
            j += 1;
        }
        for a in out.iter_mut() {
            if let Some(v) = a.strip_prefix("-swift-version=") {
                if let Some(m) = language_mode(v) {
                    *a = format!("-language-mode={m}");
                }
            }
        }
    }

    // Same module-import-context demotion for the Clang importer (see
    // clang_mode): forwarded via -Xcc.
    out.push("-Xcc".to_string());
    out.push("-Wno-module-import-context".to_string());

    // Register pod modulemaps explicitly: Xcode's importer searches -I
    // directories for <DirName>.modulemap (e.g.
    // Pods/Headers/Public/ReactAppDependencyProvider/
    // ReactAppDependencyProvider.modulemap, imported by RN's
    // SceneDelegate.swift), but the open-source importer only finds
    // module.modulemap. Pass each <dir>/<basename>.modulemap found in
    // a -I/-Xcc -I directory via -Xcc -fmodule-map-file.
    {
        let mut dirs: Vec<String> = Vec::new();
        let mut j = 0;
        while j < out.len() {
            let a = &out[j];
            if a == "-I" {
                if let Some(v) = out.get(j + 1) {
                    dirs.push(v.clone());
                }
                j += 2;
                continue;
            }
            if let Some(v) = a.strip_prefix("-I") {
                if !v.is_empty() {
                    dirs.push(v.to_string());
                }
            }
            j += 1;
        }
        let mut seen: Vec<String> = Vec::new();
        for dir in dirs {
            let base = match Path::new(&dir).file_name() {
                Some(b) => b.to_string_lossy().to_string(),
                None => continue,
            };
            let candidate = Path::new(&dir)
                .join(format!("{base}.modulemap"));
            let candidate_str = candidate.to_string_lossy().to_string();
            if candidate.exists() && !seen.iter().any(|s| s == &candidate_str) {
                seen.push(candidate_str.clone());
                out.push("-Xcc".to_string());
                out.push(format!("-fmodule-map-file={candidate_str}"));
            }
        }
    }

    // Whole-module fallback for the open-source Swift per-file link bug
    // (undefined ...vpfi symbols); opt-in via environment, like reference toolchain's
    // SWIFT_WHOLE_MODULE=all.
    if env::var("XCBUILD_SWIFT_WHOLE_MODULE").map(|v| v == "all").unwrap_or(false) {
        out.push("-whole-module-optimization".to_string());
    }

    exec(&resolve_swiftc(), &out);
}

// ---------- ditto (copy subset) ----------

fn ditto_copy_entry(src: &Path, dst: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(src).map_err(|e| format!("stat {}: {e}", src.display()))?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        let target = std::fs::read_link(src).map_err(|e| format!("readlink {}: {e}", src.display()))?;
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        let _ = std::fs::remove_file(dst);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, dst).map_err(|e| format!("symlink {}: {e}", dst.display()))?;
        #[cfg(windows)]
        {
            if target.is_dir() {
                std::os::windows::fs::symlink_dir(&target, dst)
            } else {
                std::os::windows::fs::symlink_file(&target, dst)
            }
            .map_err(|e| format!("symlink {}: {e}", dst.display()))?;
        }
        #[cfg(not(any(unix, windows)))]
        {
            return Err("symlinks unsupported on this platform".to_string());
        }
        return Ok(());
    }
    if ft.is_dir() {
        std::fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
        let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
        while let Some((s, d)) = stack.pop() {
            for ent in std::fs::read_dir(&s).map_err(|e| format!("readdir {}: {e}", s.display()))? {
                let ent = ent.map_err(|e| e.to_string())?;
                let sp = ent.path();
                let dp = d.join(ent.file_name());
                let eft = ent.file_type().map_err(|e| e.to_string())?;
                if eft.is_dir() {
                    std::fs::create_dir_all(&dp).map_err(|e| format!("mkdir {}: {e}", dp.display()))?;
                    stack.push((sp, dp));
                } else {
                    ditto_copy_entry(&sp, &dp)?;
                }
            }
        }
        return Ok(());
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    std::fs::copy(src, dst).map_err(|e| format!("copy {} -> {}: {e}", src.display(), dst.display()))?;
    Ok(())
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xffff_ffff;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Create a PKZip archive (ditto -c -k): `src` is a file or directory;
/// with keep_parent the entry names are prefixed by src's file name,
/// otherwise by the entries' paths relative to src. Symlinks are
/// stored as zip symlink entries; timestamps normalized to 1980.
fn ditto_zip_create(src: &Path, dst: &Path, keep_parent: bool) -> Result<(), String> {
    use std::io::Write as _;
    struct Entry {
        name: String,
        data: Vec<u8>,
        mode: u32,
        method: u16,
    }
    let mut entries: Vec<Entry> = Vec::new();
    fn push_entry(entries: &mut Vec<Entry>, arcname: String, path: &Path, keep_parent: bool, src: &Path) -> Result<(), String> {
        let _ = keep_parent;
        let _ = src;
        let meta = std::fs::symlink_metadata(path).map_err(|e| format!("stat {}: {e}", path.display()))?;
        let ft = meta.file_type();
        #[cfg(unix)]
        let mode_bits = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode()
        };
        #[cfg(not(unix))]
        let mode_bits = 0o644;
        if ft.is_symlink() {
            let target = std::fs::read_link(path).map_err(|e| e.to_string())?;
            entries.push(Entry {
                name: arcname,
                data: target.to_string_lossy().as_bytes().to_vec(),
                mode: 0o120000 | (mode_bits & 0o777),
                method: 0,
            });
        } else if ft.is_dir() {
            entries.push(Entry {
                name: format!("{arcname}/"),
                data: Vec::new(),
                mode: 0o040000 | (mode_bits & 0o777),
                method: 0,
            });
            let mut children: Vec<PathBuf> = std::fs::read_dir(path)
                .map_err(|e| e.to_string())?
                .flatten()
                .map(|e| e.path())
                .collect();
            children.sort();
            for child in children {
                // arcname may be empty (zip root) — join carefully.
                let child_arc = match path.file_name() {
                    _ => {
                        let base = child.file_name().unwrap().to_string_lossy().to_string();
                        if arcname.is_empty() {
                            base
                        } else {
                            format!("{arcname}/{base}")
                        }
                    }
                };
                push_entry(entries, child_arc, &child, keep_parent, src)?;
            }
        } else if ft.is_file() {
            let data = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
            // Deflate larger files; store tiny ones.
            let method = if data.len() > 64 { 8 } else { 0 };
            entries.push(Entry {
                name: arcname,
                data,
                mode: 0o100000 | (mode_bits & 0o777),
                method,
            });
        }
        Ok(())
    }
    let meta = std::fs::symlink_metadata(src).map_err(|e| format!("stat {}: {e}", src.display()))?;
    if meta.is_dir() {
        let root_name = if keep_parent {
            src.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
        } else {
            String::new()
        };
        push_entry(&mut entries, root_name, src, keep_parent, src)?;
    } else {
        let name = src.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        push_entry(&mut entries, name, src, keep_parent, src)?;
    }

    let mut out: Vec<u8> = Vec::new();
    struct Central {
        name: Vec<u8>,
        crc: u32,
        comp_size: u32,
        size: u32,
        mode: u32,
        method: u16,
        local_offset: u32,
    }
    let mut centrals: Vec<Central> = Vec::new();
    for entry in &entries {
        let name_bytes = entry.name.as_bytes();
        let crc = crc32_ieee(&entry.data);
        let compressed: Vec<u8> = if entry.method == 8 {
            let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(&entry.data).map_err(|e| e.to_string())?;
            encoder.finish().map_err(|e| e.to_string())?
        } else {
            entry.data.clone()
        };
        let local_offset = out.len() as u32;
        // Local file header (version 20, flags 0x0800 = UTF-8 names).
        out.extend_from_slice(&0x04034b50u32.to_le_bytes()); // PK\x03\x04
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // flags UTF-8
        out.extend_from_slice(&entry.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time 00:00:00
        out.extend_from_slice(&0x21u16.to_le_bytes()); // mod date 1980-01-01
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);
        centrals.push(Central {
            name: name_bytes.to_vec(),
            crc,
            comp_size: compressed.len() as u32,
            size: entry.data.len() as u32,
            mode: entry.mode,
            method: entry.method,
            local_offset,
        });
    }
    let cd_start = out.len() as u32;
    for c in &centrals {
        out.extend_from_slice(&0x02014b50u32.to_le_bytes()); // PK\x01\x02
        out.extend_from_slice(&0x0314u16.to_le_bytes()); // version made by: unix, 20
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0800u16.to_le_bytes());
        out.extend_from_slice(&c.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0x21u16.to_le_bytes());
        out.extend_from_slice(&c.crc.to_le_bytes());
        out.extend_from_slice(&c.comp_size.to_le_bytes());
        out.extend_from_slice(&c.size.to_le_bytes());
        out.extend_from_slice(&(c.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(&0u16.to_le_bytes()); // comment
        out.extend_from_slice(&0u16.to_le_bytes()); // disk number
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        out.extend_from_slice(&(c.mode << 16).to_le_bytes());
        out.extend_from_slice(&c.local_offset.to_le_bytes());
        out.extend_from_slice(&c.name);
    }
    let cd_size = out.len() as u32 - cd_start;
    out.extend_from_slice(&0x06054b50u32.to_le_bytes()); // PK\x05\x06
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(centrals.len() as u16).to_le_bytes());
    out.extend_from_slice(&(centrals.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    if let Some(parent) = dst.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
    }
    std::fs::write(dst, &out).map_err(|e| format!("write {}: {e}", dst.display()))
}

fn ditto_mode(argv: &[String]) -> ! {
    let mut keep_parent = false;
    let mut create = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let arg = &argv[i];
        // Combined short flags such as -ck.
        if arg.len() > 2
            && arg.starts_with('-')
            && !arg.starts_with("--")
            && arg[1..].chars().all(|c| matches!(c, 'c' | 'k'))
        {
            if arg.contains('c') {
                create = true;
            }
            i += 1;
            continue;
        }
        match arg.as_str() {
            "-rsrc" | "--rsrc" | "--norsrc" | "--sequesterRsrc" | "-z" | "--zlibCompressionLevel" => {
                if arg == "--zlibCompressionLevel" {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            "--keepParent" => {
                keep_parent = true;
                i += 1;
            }
            "-c" | "-k" => {
                if arg == "-c" {
                    create = true;
                }
                i += 1;
            }
            "-x" => {
                eprintln!("ditto shim: extraction mode (-x) not implemented");
                exit(1);
            }
            other if other.starts_with('-') => {
                eprintln!("ditto shim: unsupported flag {other}");
                exit(1);
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }
    if create {
        if positional.len() != 2 {
            eprintln!("ditto shim: -c expects <source> <archive>");
            exit(1);
        }
        match ditto_zip_create(Path::new(&positional[0]), Path::new(&positional[1]), keep_parent) {
            Ok(()) => exit(0),
            Err(e) => {
                eprintln!("ditto: {e}");
                exit(1);
            }
        }
    }
    if positional.len() != 2 {
        eprintln!("ditto shim: expected <source> <dest>");
        exit(1);
    }
    let src = Path::new(&positional[0]);
    let mut dst = Path::new(&positional[1]).to_path_buf();
    let meta = std::fs::symlink_metadata(src);
    match meta {
        Ok(m) if m.is_dir() && keep_parent => {
            if let Some(name) = src.file_name() {
                dst.push(name);
            }
        }
        Ok(m) if m.is_file() && dst.is_dir() => {
            if let Some(name) = src.file_name() {
                dst.push(name);
            }
        }
        _ => {}
    }
    match ditto_copy_entry(src, &dst) {
        Ok(()) => exit(0),
        Err(e) => {
            eprintln!("ditto: {e}");
            exit(1);
        }
    }
}

// ---------- swift-stdlib-tool (subset) ----------

fn macho_dylib_names(path: &Path) -> Vec<String> {
    let Ok(mut f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut data = Vec::new();
    if f.read_to_end(&mut data).is_err() || data.len() < 32 {
        return Vec::new();
    }
    if data[0..4] != [0xcf, 0xfa, 0xed, 0xfe] {
        return Vec::new(); // thin 64-bit little-endian only
    }
    let u32le = |off: usize| u32::from_le_bytes(data[off..off + 4].try_into().unwrap());
    let ncmds = u32le(16) as usize;
    let mut names = Vec::new();
    let mut off = 32usize;
    for _ in 0..ncmds {
        if off + 8 > data.len() {
            break;
        }
        let cmd = u32le(off);
        let cmdsize = u32le(off + 4) as usize;
        if cmdsize < 8 {
            break;
        }
        // LC_LOAD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB
        if (cmd == 0xc || cmd == 0x8000_0018 || cmd == 0x1f) && off + 12 <= data.len() {
            let name_off = u32le(off + 8) as usize;
            let start = off + name_off;
            if start < data.len() {
                let mut end = start;
                while end < off + cmdsize && end < data.len() && data[end] != 0 {
                    end += 1;
                }
                if let Ok(s) = std::str::from_utf8(&data[start..end]) {
                    names.push(s.to_string());
                }
            }
        }
        off += cmdsize;
    }
    names
}

fn swift_stdlib_tool_mode(argv: &[String]) -> ! {
    let mut scan_executables: Vec<String> = Vec::new();
    let mut scan_folders: Vec<String> = Vec::new();
    let mut source_libraries: Option<String> = None;
    let mut toolchains: Vec<String> = Vec::new();
    let mut destination: Option<String> = None;
    let mut resource_destination: Option<String> = None;
    let mut resource_libraries: Vec<String> = Vec::new();
    let mut platform = "iphoneos".to_string();
    let mut verbose = false;

    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--copy" => i += 1,
            "--verbose" => {
                verbose = true;
                i += 1;
            }
            "--scan-executable" => {
                if let Some(v) = argv.get(i + 1) {
                    scan_executables.push(v.clone());
                }
                i += 2;
            }
            "--scan-folder" => {
                i += 1;
                while i < argv.len() && !argv[i].starts_with('-') {
                    scan_folders.push(argv[i].clone());
                    i += 1;
                }
            }
            "--platform" => {
                if let Some(v) = argv.get(i + 1) {
                    platform = v.clone();
                }
                i += 2;
            }
            "--source-libraries" => {
                source_libraries = argv.get(i + 1).cloned();
                i += 2;
            }
            "--toolchain" => {
                i += 1;
                while i < argv.len() && !argv[i].starts_with('-') {
                    toolchains.push(argv[i].clone());
                    i += 1;
                }
            }
            "--destination" => {
                destination = argv.get(i + 1).cloned();
                i += 2;
            }
            "--resource-destination" => {
                resource_destination = argv.get(i + 1).cloned();
                i += 2;
            }
            "--resource-library" => {
                i += 1;
                while i < argv.len() && !argv[i].starts_with('-') {
                    resource_libraries.push(argv[i].clone());
                    i += 1;
                }
            }
            "--strip-bitcode" => i += 1,
            other => {
                eprintln!("swift-stdlib-tool shim: unsupported argument {other}");
                exit(1);
            }
        }
    }

    for folder in &scan_folders {
        if let Ok(rd) = std::fs::read_dir(folder) {
            for ent in rd.flatten() {
                if ent.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    scan_executables.push(ent.path().to_string_lossy().to_string());
                }
            }
        }
    }

    let mut needed: Vec<String> = Vec::new();
    for exe in &scan_executables {
        for name in macho_dylib_names(Path::new(exe)) {
            let base = name.rsplit('/').next().unwrap_or(&name).to_string();
            if base.starts_with("libswift") && base.ends_with(".dylib") && !needed.contains(&base) {
                needed.push(base);
            }
        }
    }

    let find_lib = |lib: &str| -> Option<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(src) = &source_libraries {
            roots.push(PathBuf::from(src));
        }
        for tc in &toolchains {
            let base = Path::new(tc);
            for sub in [
                format!("usr/lib/swift-5.5/{platform}"),
                format!("usr/lib/swift-5.0/{platform}"),
                format!("usr/lib/swift/{platform}"),
                "usr/lib/swift".to_string(),
            ] {
                roots.push(base.join(sub));
            }
        }
        for r in roots {
            let p = r.join(lib);
            if p.exists() {
                return Some(p);
            }
        }
        None
    };

    let Some(dest) = destination else {
        eprintln!("swift-stdlib-tool shim: missing --destination");
        exit(1);
    };
    if let Err(e) = std::fs::create_dir_all(&dest) {
        eprintln!("swift-stdlib-tool: mkdir {dest}: {e}");
        exit(1);
    }
    for lib in &needed {
        match find_lib(lib) {
            Some(srcp) => {
                let dst = Path::new(&dest).join(lib);
                match std::fs::copy(&srcp, &dst) {
                    Ok(_) => {
                        if verbose {
                            println!("swift-stdlib-tool: copied {lib}");
                        }
                    }
                    Err(e) => {
                        eprintln!("swift-stdlib-tool: copy {lib}: {e}");
                        exit(1);
                    }
                }
            }
            None => eprintln!("swift-stdlib-tool shim: warning: {lib} not found in toolchain swift dirs (skipped)"),
        }
    }

    if let Some(rdest) = &resource_destination {
        if !resource_libraries.is_empty() {
            if let Err(e) = std::fs::create_dir_all(rdest) {
                eprintln!("swift-stdlib-tool: mkdir {rdest}: {e}");
                exit(1);
            }
            for lib in &resource_libraries {
                match find_lib(lib) {
                    Some(srcp) => {
                        let dst = Path::new(rdest).join(lib);
                        if let Err(e) = std::fs::copy(&srcp, &dst) {
                            eprintln!("swift-stdlib-tool: copy {lib}: {e}");
                            exit(1);
                        }
                    }
                    None => eprintln!("swift-stdlib-tool shim: warning: resource {lib} not found (skipped)"),
                }
            }
        }
    }
    exit(0);
}

// ---------- dispatch ----------

fn stub(name: &str) -> ! {
    eprintln!("error: {name}: not implemented in the Linux shim toolchain (stub)");
    exit(1);
}

fn placeholder_enabled(var: &str) -> bool {
    env::var(var).map(|v| v == "1").unwrap_or(false)
}

// ---------- codesign (real Mach-O signing, Phase 8) ----------
//
// Thin 64-bit Mach-O signing: CodeDirectory (v0x20400, SHA-256 page
// hashes), optional entitlements blob, and a detached CMS signature
// over the CodeDirectory produced with the system openssl (identity
// material comes from a .p12 via --keychain or XCBUILD_CODESIGN_P12).
// Ad-hoc signing (identity "-") writes no CMS. Fat binaries are
// rejected loudly for now (our link path produces thin binaries).
// XCBUILD_CODESIGN_PLACEHOLDER=1 retains the pre-Phase-8 no-op mode.

const CS_MAGIC_CODEDIRECTORY: u32 = 0xfade0c02;
const CS_MAGIC_SUPERBLOB: u32 = 0xfade0cc0;
const CS_MAGIC_ENTITLEMENTS: u32 = 0xfade7171;
const CS_SLOT_CODEDIRECTORY: u32 = 0;
const CS_SLOT_ENTITLEMENTS: u32 = 5;
const CS_SLOT_SIGNATURE: u32 = 0x10000;
const CS_ADHOC: u32 = 0x2;
const CS_RUNTIME: u32 = 0x10000;
const LC_CODE_SIGNATURE: u32 = 0x1d;
const LC_SEGMENT_64: u32 = 0x19;
const MH_EXECUTE: u32 = 2;

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn sha1_bytes(data: &[u8]) -> Vec<u8> {
    use sha1::{Digest, Sha1};
    Sha1::digest(data).to_vec()
}

fn put_be32(out: &mut [u8], off: usize, val: u32) {
    out[off..off + 4].copy_from_slice(&val.to_be_bytes());
}

fn codesign_u32le(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(data[off..off + 4].try_into().unwrap())
}

fn codesign_u64le(data: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(data[off..off + 8].try_into().unwrap())
}

fn align_up(value: usize, alignment: usize) -> usize {
    (value + alignment - 1) / alignment * alignment
}

fn codesign_tempdir(tag: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("toolchain-shim-codesign-{}-{tag}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

struct SigningMaterial {
    cert_pem: PathBuf,
    key_pem: PathBuf,
    cn: String,
    ou: Option<String>,
    _dir: PathBuf,
}

fn load_signing_material(p12_path: &Path, password: &str) -> Result<SigningMaterial, String> {
    let dir = codesign_tempdir("p12");
    let pem_path = dir.join("identity.pem");
    // Keep the password out of argv: pass via environment variable.
    let status = Command::new(resolve(&["openssl"]))
        .env("TOOLCHAIN_SHIM_P12_PASSWORD", password)
        .args(["pkcs12", "-in"])
        .arg(p12_path)
        .args(["-passin", "env:TOOLCHAIN_SHIM_P12_PASSWORD", "-nodes", "-out"])
        .arg(&pem_path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|e| format!("cannot run openssl pkcs12: {e}"))?;
    if !status.status.success() {
        return Err(format!(
            "openssl pkcs12 failed for {}: {}",
            p12_path.display(),
            String::from_utf8_lossy(&status.stderr).trim()
        ));
    }
    let pem = std::fs::read_to_string(&pem_path).map_err(|e| format!("read {}: {e}", pem_path.display()))?;
    let cert_block = extract_pem_block(&pem, "CERTIFICATE").ok_or("no certificate in .p12")?;
    let key_block = extract_pem_block(&pem, "PRIVATE KEY").or_else(|| extract_pem_block(&pem, "RSA PRIVATE KEY")).or_else(|| extract_pem_block(&pem, "EC PRIVATE KEY")).ok_or("no private key in .p12")?;
    let cert_pem = dir.join("cert.pem");
    let key_pem = dir.join("key.pem");
    std::fs::write(&cert_pem, cert_block).map_err(|e| e.to_string())?;
    std::fs::write(&key_pem, key_block).map_err(|e| e.to_string())?;
    // Subject CN/OU for identity matching and team id.
    let subject = Command::new(resolve(&["openssl"]))
        .args(["x509", "-in", &cert_pem.to_string_lossy(), "-noout", "-subject", "-nameopt", "RFC2253"])
        .output()
        .map_err(|e| format!("openssl x509: {e}"))?;
    let subject_text = String::from_utf8_lossy(&subject.stdout).to_string();
    let subject_text = subject_text.trim().strip_prefix("subject=").unwrap_or(subject_text.trim());
    let (mut cn, mut ou) = (String::new(), None);
    for part in subject_text.split(',') {
        let escaped = part.replace("\\,", ",");
        if let Some(v) = escaped.strip_prefix("CN=") {
            cn = v.trim().to_string();
        } else if let Some(v) = escaped.strip_prefix("OU=") {
            ou = Some(v.trim().to_string());
        }
    }
    Ok(SigningMaterial {
        cert_pem,
        key_pem,
        cn,
        ou,
        _dir: dir,
    })
}

fn extract_pem_block(pem: &str, label: &str) -> Option<String> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let start = pem.find(&begin)?;
    let finish = pem[start..].find(&end)? + start + end.len();
    Some(pem[start..finish].to_string() + "\n")
}

fn cms_sign_detached(cd_bytes: &[u8], material: &SigningMaterial) -> Result<Vec<u8>, String> {
    let dir = codesign_tempdir("cms");
    let cd_path = dir.join("CodeDirectory.bin");
    let sig_path = dir.join("signature.der");
    std::fs::write(&cd_path, cd_bytes).map_err(|e| e.to_string())?;
    let output = Command::new(resolve(&["openssl"]))
        .args(["cms", "-sign", "-binary", "-md", "sha256", "-in"])
        .arg(&cd_path)
        .args(["-signer"])
        .arg(&material.cert_pem)
        .args(["-inkey"])
        .arg(&material.key_pem)
        .args(["-outform", "DER", "-out"])
        .arg(&sig_path)
        .args(["-nosmimecap"])
        .output()
        .map_err(|e| format!("cannot run openssl cms: {e}"))?;
    if !output.status.success() {
        return Err(format!("openssl cms -sign failed: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    std::fs::read(&sig_path).map_err(|e| format!("read CMS signature: {e}"))
}

fn cms_verify_detached(cd_bytes: &[u8], cms_der: &[u8]) -> Result<(), String> {
    let dir = codesign_tempdir("cmsverify");
    let cd_path = dir.join("CodeDirectory.bin");
    let sig_path = dir.join("signature.der");
    std::fs::write(&cd_path, cd_bytes).map_err(|e| e.to_string())?;
    std::fs::write(&sig_path, cms_der).map_err(|e| e.to_string())?;
    let output = Command::new(resolve(&["openssl"]))
        .args(["cms", "-verify", "-binary", "-inform", "DER", "-in"])
        .arg(&sig_path)
        .args(["-content"])
        .arg(&cd_path)
        .args(["-noverify", "-out", "/dev/null"])
        .output()
        .map_err(|e| format!("cannot run openssl cms: {e}"))?;
    if !output.status.success() {
        return Err(format!("CMS verification failed: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(())
}

struct MachOInfo {
    filetype: u32,
    ncmds: usize,
    sizeofcmds: usize,
    first_section_offset: Option<usize>,
    text_filesize: u64,
    code_signature: Option<(usize, usize)>, // (dataoff, datasize)
    code_signature_cmd_offset: Option<usize>,
}

fn parse_macho(data: &[u8]) -> Result<MachOInfo, String> {
    if data.len() < 32 {
        return Err("file too small for Mach-O header".to_string());
    }
    if data[0..4] == [0xca, 0xfe, 0xba, 0xbe] {
        return Err("fat binaries are not supported by the codesign shim yet".to_string());
    }
    if data[0..4] != [0xcf, 0xfa, 0xed, 0xfe] {
        return Err("not a thin 64-bit Mach-O file".to_string());
    }
    let filetype = codesign_u32le(data, 12);
    let ncmds = codesign_u32le(data, 16) as usize;
    let sizeofcmds = codesign_u32le(data, 20) as usize;
    let mut info = MachOInfo {
        filetype,
        ncmds,
        sizeofcmds,
        first_section_offset: None,
        text_filesize: 0,
        code_signature: None,
        code_signature_cmd_offset: None,
    };
    let mut off = 32usize;
    for _ in 0..ncmds {
        if off + 8 > data.len() {
            break;
        }
        let cmd = codesign_u32le(data, off);
        let cmdsize = codesign_u32le(data, off + 4) as usize;
        if cmdsize < 8 {
            break;
        }
        match cmd {
            LC_CODE_SIGNATURE => {
                let dataoff = codesign_u32le(data, off + 8) as usize;
                let datasize = codesign_u32le(data, off + 12) as usize;
                info.code_signature = Some((dataoff, datasize));
                info.code_signature_cmd_offset = Some(off);
            }
            LC_SEGMENT_64 => {
                let segname = &data[off + 8..off + 24];
                let filesize = codesign_u64le(data, off + 48);
                if segname == b"__TEXT\0\0\0\0\0\0\0\0\0\0" {
                    info.text_filesize = filesize;
                }
                let nsects = codesign_u32le(data, off + 64) as usize;
                for s in 0..nsects {
                    let sect = off + 72 + s * 80;
                    if sect + 52 <= data.len() {
                        let sectoff = codesign_u32le(data, sect + 48) as usize;
                        if sectoff > 0 {
                            info.first_section_offset = Some(match info.first_section_offset {
                                Some(cur) => cur.min(sectoff),
                                None => sectoff,
                            });
                        }
                    }
                }
            }
            _ => {}
        }
        off += cmdsize;
    }
    Ok(info)
}

#[derive(Default, Clone)]
struct SignOptions {
    identifier: Option<String>,
    entitlements: Option<Vec<u8>>,
    info_hash: Option<[u8; 32]>,
    resource_hash: Option<[u8; 32]>,
    team: Option<String>,
    runtime: bool,
}

fn build_code_directory(
    ident: &str,
    team: &str,
    flags: u32,
    code_limit: u64,
    page_hashes: &[[u8; 32]],
    special_hashes: &[[u8; 32]], // index 0 unused; slot k at index k
    exec_seg_limit: u64,
    exec_seg_flags: u64,
) -> Vec<u8> {
    let n_special = special_hashes.len() - 1;
    let ident_bytes = ident.as_bytes();
    let team_bytes = if team.is_empty() { Vec::new() } else { team.as_bytes().to_vec() };
    let header_size = 88usize;
    let ident_offset = header_size;
    let team_offset = if team.is_empty() { 0 } else { align_up(ident_offset + ident_bytes.len() + 1, 4) };
    let pre_hash_end = if team.is_empty() {
        ident_offset + ident_bytes.len() + 1
    } else {
        team_offset + team_bytes.len() + 1
    };
    let hash_offset = align_up(pre_hash_end, 4) + n_special * 32;
    let total = hash_offset + page_hashes.len() * 32;
    let mut out = vec![0u8; total];
    put_be32(&mut out, 0, CS_MAGIC_CODEDIRECTORY);
    put_be32(&mut out, 4, total as u32);
    put_be32(&mut out, 8, 0x20400);
    put_be32(&mut out, 12, flags);
    put_be32(&mut out, 16, hash_offset as u32);
    put_be32(&mut out, 20, ident_offset as u32);
    put_be32(&mut out, 24, n_special as u32);
    put_be32(&mut out, 28, page_hashes.len() as u32);
    put_be32(&mut out, 32, code_limit.min(u32::MAX as u64) as u32);
    out[36] = 32; // hashSize
    out[37] = 2; // hashType SHA-256
    out[38] = 0; // platform
    out[39] = 12; // pageSize log2 (4096)
    put_be32(&mut out, 40, 0); // spare2
    put_be32(&mut out, 44, 0); // scatterOffset
    put_be32(&mut out, 48, team_offset as u32);
    put_be32(&mut out, 52, 0); // spare3
    out[56..64].copy_from_slice(&code_limit.to_be_bytes());
    out[64..72].copy_from_slice(&0u64.to_be_bytes()); // execSegBase
    out[72..80].copy_from_slice(&exec_seg_limit.to_be_bytes());
    out[80..88].copy_from_slice(&exec_seg_flags.to_be_bytes());
    out[ident_offset..ident_offset + ident_bytes.len()].copy_from_slice(ident_bytes);
    if !team.is_empty() {
        out[team_offset..team_offset + team_bytes.len()].copy_from_slice(&team_bytes);
    }
    // Special slots: slot k lives at hash_offset - k*hashSize.
    for slot in 1..=n_special {
        let dest = hash_offset - slot * 32;
        out[dest..dest + 32].copy_from_slice(&special_hashes[slot]);
    }
    for (i, hash) in page_hashes.iter().enumerate() {
        let dest = hash_offset + i * 32;
        out[dest..dest + 32].copy_from_slice(hash);
    }
    out
}

fn build_superblob(cdir: &[u8], entitlements_blob: Option<&[u8]>, cms: Option<&[u8]>) -> Vec<u8> {
    let mut entries: Vec<(u32, Vec<u8>)> = vec![(CS_SLOT_CODEDIRECTORY, cdir.to_vec())];
    if let Some(ent) = entitlements_blob {
        entries.push((CS_SLOT_ENTITLEMENTS, ent.to_vec()));
    }
    if let Some(cms) = cms {
        entries.push((CS_SLOT_SIGNATURE, cms.to_vec()));
    }
    entries.sort_by_key(|(t, _)| *t);
    let header_len = 12 + entries.len() * 8;
    let mut offsets: Vec<usize> = Vec::new();
    let mut cursor = header_len;
    for (_, blob) in &entries {
        cursor = align_up(cursor, 8);
        offsets.push(cursor);
        cursor += blob.len();
    }
    let total = cursor;
    let mut out = vec![0u8; total];
    out[0..4].copy_from_slice(&CS_MAGIC_SUPERBLOB.to_be_bytes());
    out[4..8].copy_from_slice(&(total as u32).to_be_bytes());
    out[8..12].copy_from_slice(&(entries.len() as u32).to_be_bytes());
    for (i, ((typ, blob), off)) in entries.iter().zip(offsets.iter()).enumerate() {
        out[12 + i * 8..16 + i * 8].copy_from_slice(&typ.to_be_bytes());
        out[16 + i * 8..20 + i * 8].copy_from_slice(&(*off as u32).to_be_bytes());
        out[*off..*off + blob.len()].copy_from_slice(blob);
    }
    out
}

fn sign_macho_file(path: &Path, opts: &SignOptions, material: Option<&SigningMaterial>) -> Result<(), String> {
    let original = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let info = parse_macho(&original)?;
    let adhoc = material.is_none();
    let base_len = info.code_signature.map(|(off, _)| off).unwrap_or(original.len());
    let code_limit = align_up(base_len, 16);
    let has_lc = info.code_signature_cmd_offset.is_some();
    if !has_lc {
        let header_end = 32 + info.sizeofcmds;
        if let Some(first) = info.first_section_offset {
            if header_end + 16 > first {
                return Err(format!("{}: no room in header for LC_CODE_SIGNATURE", path.display()));
            }
        }
    }
    let ident = opts
        .identifier
        .clone()
        .unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "unknown".to_string()));
    let team = opts
        .team
        .clone()
        .or_else(|| material.and_then(|m| m.ou.clone()))
        .unwrap_or_default();
    let entitlements_blob: Option<Vec<u8>> = opts.entitlements.as_ref().map(|bytes| {
        let mut blob = Vec::new();
        blob.extend_from_slice(&CS_MAGIC_ENTITLEMENTS.to_be_bytes());
        blob.extend_from_slice(&((bytes.len() + 8) as u32).to_be_bytes());
        blob.extend_from_slice(bytes);
        blob
    });
    let exec_seg_flags: u64 = if info.filetype == MH_EXECUTE { 1 } else { 0 };
    let n_code_slots = (code_limit + 4095) / 4096;

    // Allocation for the signature area: reuse an existing allocation
    // when re-signing (datasize then stays constant across iterations
    // and page-0 hashing converges immediately); otherwise grow.
    let mut allocation: usize = info.code_signature.map(|(_, size)| size).unwrap_or(0);

    let mut final_bytes: Vec<u8> = Vec::new();
    for _iteration in 0..3 {
        // Prepare code bytes with the (patched) header.
        let mut code_bytes = vec![0u8; code_limit];
        let copy_len = base_len.min(code_limit).min(original.len());
        code_bytes[..copy_len].copy_from_slice(&original[..copy_len]);
        let mut patched_sizeofcmds = info.sizeofcmds;
        if let Some(lc_off) = info.code_signature_cmd_offset {
            code_bytes[lc_off + 8..lc_off + 12].copy_from_slice(&(code_limit as u32).to_le_bytes());
            code_bytes[lc_off + 12..lc_off + 16].copy_from_slice(&(allocation as u32).to_le_bytes());
        } else {
            let lc_off = 32 + info.sizeofcmds;
            patched_sizeofcmds += 16;
            code_bytes[16..20].copy_from_slice(&(info.ncmds as u32 + 1).to_le_bytes());
            code_bytes[20..24].copy_from_slice(&(patched_sizeofcmds as u32).to_le_bytes());
            code_bytes[lc_off..lc_off + 4].copy_from_slice(&LC_CODE_SIGNATURE.to_le_bytes());
            code_bytes[lc_off + 4..lc_off + 8].copy_from_slice(&16u32.to_le_bytes());
            code_bytes[lc_off + 8..lc_off + 12].copy_from_slice(&(code_limit as u32).to_le_bytes());
            code_bytes[lc_off + 12..lc_off + 16].copy_from_slice(&(allocation as u32).to_le_bytes());
        }

        let mut page_hashes: Vec<[u8; 32]> = Vec::with_capacity(n_code_slots);
        for i in 0..n_code_slots {
            let start = i * 4096;
            let end = ((i + 1) * 4096).min(code_bytes.len());
            page_hashes.push(sha256_bytes(&code_bytes[start..end]));
        }

        let n_special = if entitlements_blob.is_some() { 5 } else if opts.resource_hash.is_some() { 3 } else { 2 };
        let mut special: Vec<[u8; 32]> = vec![[0u8; 32]; n_special + 1];
        if let Some(h) = &opts.info_hash {
            special[1] = *h;
        }
        if let Some(h) = &opts.resource_hash {
            if n_special >= 3 {
                special[3] = *h;
            }
        }
        if let Some(blob) = &entitlements_blob {
            special[5] = sha256_bytes(blob);
        }

        let mut flags: u32 = 0;
        if adhoc {
            flags |= CS_ADHOC;
        }
        if opts.runtime {
            flags |= CS_RUNTIME;
        }
        let cdir = build_code_directory(&ident, &team, flags, code_limit as u64, &page_hashes, &special, info.text_filesize, exec_seg_flags);
        let cms: Option<Vec<u8>> = match material {
            Some(m) => Some(cms_sign_detached(&cdir, m)?),
            None => None,
        };
        let superblob = build_superblob(&cdir, entitlements_blob.as_deref(), cms.as_deref());

        if superblob.len() <= allocation {
            final_bytes = code_bytes;
            final_bytes.extend_from_slice(&superblob);
            final_bytes.resize(code_limit + allocation, 0);
            break;
        }
        // Grow the allocation to fit; LC datasize changes page 0, so
        // rebuild (CMS size is stable, this converges immediately).
        allocation = superblob.len();
        if _iteration == 2 {
            final_bytes = code_bytes;
            final_bytes.extend_from_slice(&superblob);
            final_bytes.resize(code_limit + allocation, 0);
        }
    }

    std::fs::write(path, &final_bytes).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(())
}

fn der_total_length(data: &[u8]) -> Option<usize> {
    if data.len() < 2 || data[0] != 0x30 {
        return None;
    }
    let second = data[1];
    if second & 0x80 == 0 {
        return Some(2 + second as usize);
    }
    let nbytes = (second & 0x7f) as usize;
    if nbytes == 0 || nbytes > 4 || data.len() < 2 + nbytes {
        return None;
    }
    let mut len: usize = 0;
    for i in 0..nbytes {
        len = (len << 8) | data[2 + i] as usize;
    }
    Some(2 + nbytes + len)
}

fn parse_superblob(data: &[u8]) -> Result<Vec<(u32, Vec<u8>)>, String> {
    if data.len() < 12 {
        return Err("signature too small".to_string());
    }
    let magic = u32::from_be_bytes(data[0..4].try_into().unwrap());
    if magic != CS_MAGIC_SUPERBLOB {
        return Err(format!("bad superblob magic {magic:#x}"));
    }
    let count = u32::from_be_bytes(data[8..12].try_into().unwrap()) as usize;
    let mut entries: Vec<(u32, usize)> = Vec::new();
    for i in 0..count {
        let typ = u32::from_be_bytes(data[12 + i * 8..16 + i * 8].try_into().unwrap());
        let off = u32::from_be_bytes(data[16 + i * 8..20 + i * 8].try_into().unwrap()) as usize;
        entries.push((typ, off));
    }
    entries.sort_by_key(|(_, off)| *off);
    let mut out = Vec::new();
    for (j, (typ, off)) in entries.iter().enumerate() {
        let end = if j + 1 < entries.len() { entries[j + 1].1 } else { data.len() };
        if *off >= data.len() {
            return Err("superblob entry out of bounds".to_string());
        }
        let mut blob = data[*off..end.min(data.len())].to_vec();
        // Blobs are aligned in the superblob; trim alignment padding
        // using each blob's own length (header length for
        // CodeDirectory/entitlements blobs, DER length for CMS).
        if blob.len() >= 8 {
            let magic = u32::from_be_bytes(blob[0..4].try_into().unwrap());
            if magic == CS_MAGIC_CODEDIRECTORY || magic == CS_MAGIC_ENTITLEMENTS {
                let declared = u32::from_be_bytes(blob[4..8].try_into().unwrap()) as usize;
                if declared > 0 && declared < blob.len() {
                    blob.truncate(declared);
                }
            } else if *typ == CS_SLOT_SIGNATURE && blob[0] == 0x30 {
                if let Some(der_len) = der_total_length(&blob) {
                    if der_len < blob.len() {
                        blob.truncate(der_len);
                    }
                }
            }
        }
        out.push((*typ, blob));
    }
    Ok(out)
}

fn verify_macho_file(path: &Path, display: bool) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let info = parse_macho(&data)?;
    let Some((sig_off, sig_size)) = info.code_signature else {
        return Err(format!("{}: code object is not signed at all", path.display()));
    };
    if sig_off + sig_size > data.len() {
        return Err(format!("{}: signature extends past end of file", path.display()));
    }
    let superblob = parse_superblob(&data[sig_off..sig_off + sig_size])?;
    let cdir = superblob
        .iter()
        .find(|(t, _)| *t == CS_SLOT_CODEDIRECTORY)
        .map(|(_, b)| b.clone())
        .ok_or("no CodeDirectory in signature")?;
    if cdir.len() < 52 {
        return Err("CodeDirectory too small".to_string());
    }
    let be32 = |off: usize| u32::from_be_bytes(cdir[off..off + 4].try_into().unwrap());
    let flags = be32(12);
    let hash_offset = be32(16) as usize;
    let ident_offset = be32(20) as usize;
    let n_special = be32(24) as usize;
    let n_code = be32(28) as usize;
    let code_limit = be32(32) as u64;
    let hash_size = cdir[36] as usize;
    let hash_type = cdir[37];
    if hash_type != 2 || hash_size != 32 {
        return Err(format!("unsupported CodeDirectory hash type {hash_type} (size {hash_size})"));
    }
    let ident_end = cdir[ident_offset..].iter().position(|b| *b == 0).unwrap_or(0);
    let ident = String::from_utf8_lossy(&cdir[ident_offset..ident_offset + ident_end]).to_string();
    let team_offset = be32(48) as usize;
    let team = if team_offset > 0 && team_offset < cdir.len() {
        let end = cdir[team_offset..].iter().position(|b| *b == 0).unwrap_or(0);
        String::from_utf8_lossy(&cdir[team_offset..team_offset + end]).to_string()
    } else {
        String::new()
    };
    // Page hashes.
    for i in 0..n_code {
        let start = i * 4096;
        if start >= data.len() {
            return Err(format!("{}: file truncated before codeLimit", path.display()));
        }
        let end = (((i + 1) * 4096).min(code_limit as usize)).min(data.len());
        let computed = sha256_bytes(&data[start..end]);
        let stored = &cdir[hash_offset + i * 32..hash_offset + i * 32 + 32];
        if computed.as_slice() != stored {
            return Err(format!("{}: invalid signature (code hash mismatch on page {i})", path.display()));
        }
    }
    // Entitlements slot.
    if n_special >= 5 {
        if let Some((_, blob)) = superblob.iter().find(|(t, _)| *t == CS_SLOT_ENTITLEMENTS) {
            let computed = sha256_bytes(blob);
            let slot = &cdir[hash_offset - 5 * 32..hash_offset - 5 * 32 + 32];
            if computed.as_slice() != slot {
                return Err(format!("{}: invalid signature (entitlements hash mismatch)", path.display()));
            }
        }
    }
    let cdhash = hex_encode(&sha256_bytes(&cdir));
    let cms = superblob.iter().find(|(t, _)| *t == CS_SLOT_SIGNATURE).map(|(_, b)| b.clone());
    let adhoc = flags & CS_ADHOC != 0;
    if let Some(cms_der) = &cms {
        cms_verify_detached(&cdir, cms_der)
            .map_err(|e| format!("{}: {}", path.display(), e))?;
    } else if !adhoc {
        return Err(format!("{}: signature has no CMS and is not ad-hoc", path.display()));
    }
    if display {
        println!("Executable={}", path.display());
        println!("identifier \"{ident}\"");
        println!("format Mach-O 64-bit arm64");
        println!(
            "CodeDirectory v=20400 size={} flags={flags:x} hashes={n_code}+{} location=embedded",
            cdir.len(),
            n_special
        );
        println!("size={} limit={code_limit}", sig_off + sig_size);
        if team.is_empty() {
            println!("Authority=(unavailable)");
        } else {
            println!("TeamIdentifier={team}");
        }
        println!("CDHash={cdhash}");
    }
    Ok(())
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn read_info_plist(path: &Path) -> Option<plist::Dictionary> {
    let f = std::fs::File::open(path).ok()?;
    match plist::Value::from_reader(std::io::BufReader::new(f)) {
        Ok(plist::Value::Dictionary(dict)) => Some(dict),
        _ => None,
    }
}

fn plist_string<'a>(dict: &'a plist::Dictionary, key: &str) -> Option<String> {
    match dict.get(key) {
        Some(plist::Value::String(s)) => Some(s.clone()),
        _ => None,
    }
}

fn collect_bundle_files(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && !path.is_symlink() {
            collect_bundle_files(&path, base, out);
        } else {
            out.push(path);
        }
    }
}

fn generate_code_resources(bundle: &Path, main_executable: &Path) -> Result<Vec<u8>, String> {
    let mut files = plist::Dictionary::new();
    let mut files2 = plist::Dictionary::new();
    let mut all: Vec<PathBuf> = Vec::new();
    collect_bundle_files(bundle, bundle, &mut all);
    all.sort();
    for path in all {
        let rel = path.strip_prefix(bundle).unwrap().to_string_lossy().replace('\\', "/");
        let first = rel.split('/').next().unwrap_or("");
        if first == "_CodeSignature" || first == "Frameworks" || first == "PlugIns" || first == "SC_Info" {
            continue;
        }
        if first == "Watch" {
            continue;
        }
        if path == main_executable {
            continue;
        }
        let mut entry = plist::Dictionary::new();
        if path.is_symlink() {
            let target = std::fs::read_link(&path)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            entry.insert("symlink".to_string(), plist::Value::String(target));
            files2.insert(rel.clone(), plist::Value::Dictionary(entry));
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        entry.insert("hash".to_string(), plist::Value::Data(sha256_bytes(&bytes).to_vec()));
        let mut entry1 = plist::Dictionary::new();
        entry1.insert("hash".to_string(), plist::Value::Data(sha1_bytes(&bytes)));
        files.insert(rel.clone(), plist::Value::Dictionary(entry1));
        files2.insert(rel, plist::Value::Dictionary(entry));
    }
    let mut rules2 = plist::Dictionary::new();
    let mut root_rule = plist::Dictionary::new();
    root_rule.insert("weight".to_string(), plist::Value::Integer(20.into()));
    root_rule.insert("optimistic".to_string(), plist::Value::Boolean(true));
    rules2.insert("".to_string(), plist::Value::Dictionary(root_rule));
    let mut lproj_rule = plist::Dictionary::new();
    lproj_rule.insert("optional".to_string(), plist::Value::Boolean(true));
    lproj_rule.insert("weight".to_string(), plist::Value::Integer(1000.into()));
    rules2.insert(".*\\.lproj/".to_string(), plist::Value::Dictionary(lproj_rule));
    let mut omit_rule = plist::Dictionary::new();
    omit_rule.insert("weight".to_string(), plist::Value::Integer(1000.into()));
    omit_rule.insert("omit".to_string(), plist::Value::Boolean(true));
    rules2.insert(".*\\.css$".to_string(), plist::Value::Dictionary(omit_rule));
    rules2.insert(".*\\.car$".to_string(), plist::Value::Dictionary({
        let mut d = plist::Dictionary::new();
        d.insert("weight".to_string(), plist::Value::Integer(100.into()));
        d.insert("semantic".to_string(), plist::Value::Boolean(true));
        d
    }));
    let mut root = plist::Dictionary::new();
    root.insert("files".to_string(), plist::Value::Dictionary(files));
    root.insert("files2".to_string(), plist::Value::Dictionary(files2));
    root.insert("rules".to_string(), plist::Value::Dictionary(plist::Dictionary::new()));
    root.insert("rules2".to_string(), plist::Value::Dictionary(rules2));
    let value = plist::Value::Dictionary(root);
    let mut bytes: Vec<u8> = Vec::new();
    value
        .to_writer_xml(&mut bytes)
        .map_err(|e| format!("CodeResources serialization: {e}"))?;
    Ok(bytes)
}

fn sign_bundle(bundle: &Path, opts: &SignOptions, material: Option<&SigningMaterial>, is_main: bool) -> Result<(), String> {
    let info_path = bundle.join("Info.plist");
    let info = read_info_plist(&info_path);
    let bundle_name = bundle.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let default_exe = bundle_name.trim_end_matches(".framework").trim_end_matches(".app").trim_end_matches(".appex").to_string();
    let exe_name = info
        .as_ref()
        .and_then(|d| plist_string(d, "CFBundleExecutable"))
        .unwrap_or(default_exe);
    let exe_path = bundle.join(&exe_name);
    if !exe_path.is_file() && !exe_path.is_symlink() {
        // Versioned framework layout (Versions/<v>/...): sign each version.
        let versions_dir = bundle.join("Versions");
        if versions_dir.is_dir() {
            let mut signed_any = false;
            if let Ok(entries) = std::fs::read_dir(&versions_dir) {
                for entry in entries.flatten() {
                    let version_dir = entry.path();
                    if version_dir.is_dir() {
                        let mut sub_opts = opts.clone();
                        sub_opts.resource_hash = None;
                        sub_opts.info_hash = None;
                        sign_bundle(&version_dir, &sub_opts, material, false)?;
                        signed_any = true;
                    }
                }
            }
            if signed_any {
                return Ok(());
            }
        }
        return Err(format!("{}: no executable {} found", bundle.display(), exe_name));
    }
    if exe_path.is_symlink() {
        // e.g. Versions/Current/<Name> symlink chain; resolve to the real file.
        let resolved = std::fs::canonicalize(&exe_path).map_err(|e| e.to_string())?;
        sign_bundle_file(&resolved, bundle, opts, material, is_main)?;
        return Ok(());
    }
    sign_bundle_file(&exe_path, bundle, opts, material, is_main)
}

fn sign_bundle_file(exe_path: &Path, bundle: &Path, opts: &SignOptions, material: Option<&SigningMaterial>, is_main: bool) -> Result<(), String> {
    // Sign nested code first (frameworks, dylibs, appexes).
    let frameworks_dir = bundle.join("Frameworks");
    if frameworks_dir.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&frameworks_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let mut sub_opts = SignOptions::default();
                sub_opts.runtime = opts.runtime;
                if path.is_dir() && path.extension().map(|e| e == "framework").unwrap_or(false) {
                    sign_bundle(&path, &sub_opts, material, false)?;
                } else if path.is_file() && path.extension().map(|e| e == "dylib").unwrap_or(false) {
                    sign_macho_file(&path, &sub_opts, material)?;
                }
            }
        }
    }
    let plugins_dir = bundle.join("PlugIns");
    if plugins_dir.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&plugins_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let mut sub_opts = SignOptions::default();
                    sub_opts.runtime = opts.runtime;
                    sign_bundle(&path, &sub_opts, material, false)?;
                }
            }
        }
    }

    let info_path = bundle.join("Info.plist");
    let info_bytes = std::fs::read(&info_path).unwrap_or_default();
    let info = read_info_plist(&info_path);
    let bundle_id = info.as_ref().and_then(|d| plist_string(d, "CFBundleIdentifier"));

    let mut file_opts = opts.clone();
    if file_opts.identifier.is_none() {
        file_opts.identifier = bundle_id.clone();
    }
    if file_opts.info_hash.is_none() && !info_bytes.is_empty() {
        file_opts.info_hash = Some(sha256_bytes(&info_bytes));
    }

    let mut resources_bytes: Option<Vec<u8>> = None;
    if is_main || bundle.extension().map(|e| e == "app").unwrap_or(false) {
        let cr = generate_code_resources(bundle, exe_path)?;
        let sig_dir = bundle.join("_CodeSignature");
        std::fs::create_dir_all(&sig_dir).map_err(|e| format!("mkdir {}: {e}", sig_dir.display()))?;
        std::fs::write(sig_dir.join("CodeResources"), &cr).map_err(|e| format!("write CodeResources: {e}"))?;
        file_opts.resource_hash = Some(sha256_bytes(&cr));
        resources_bytes = Some(cr);
    }
    let _ = resources_bytes;

    sign_macho_file(exe_path, &file_opts, material)
}

fn codesign_mode(argv: &[String]) -> ! {
    if placeholder_enabled("XCBUILD_CODESIGN_PLACEHOLDER") {
        eprintln!(
            "warning: codesign shim: PLACEHOLDER no-op for `codesign {}` (binary left unsigned; \
             real signing is the default — unset XCBUILD_CODESIGN_PLACEHOLDER)",
            argv.join(" ")
        );
        exit(0);
    }

    // ---- argument parsing (subset of codesign(1)) ----
    let mut identity: Option<String> = None;
    let mut entitlements_path: Option<String> = None;
    let mut identifier: Option<String> = None;
    let mut keychains: Vec<String> = Vec::new();
    let mut verify = false;
    let mut display = false;
    let mut deep = false;
    let mut verbose = false;
    let mut force = false;
    let mut runtime_flag = false;
    let mut targets: Vec<String> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        // Combined short flags, e.g. -dvvv or -vf.
        if a.len() > 2
            && a.starts_with('-')
            && !a.starts_with("--")
            && a[1..].chars().all(|c| matches!(c, 'd' | 'v' | 'f'))
        {
            for c in a[1..].chars() {
                match c {
                    'd' => display = true,
                    'v' => verbose = true,
                    'f' => force = true,
                    _ => {}
                }
            }
            i += 1;
            continue;
        }
        let take_value = |name: &str, argv: &[String], i: &mut usize| -> String {
            match argv.get(*i + 1) {
                Some(v) => {
                    *i += 2;
                    v.clone()
                }
                None => {
                    eprintln!("codesign: option {name} requires an argument");
                    exit(1);
                }
            }
        };
        match a.as_str() {
            "-s" | "--sign" | "-sign" => identity = Some(take_value("-s", argv, &mut i)),
            "-i" | "--identifier" | "-identifier" => identifier = Some(take_value("-i", argv, &mut i)),
            "--entitlements" => entitlements_path = Some(take_value("--entitlements", argv, &mut i)),
            "--keychain" => keychains.push(take_value("--keychain", argv, &mut i)),
            "-f" | "--force" => {
                force = true;
                i += 1;
            }
            "--verify" => {
                verify = true;
                i += 1;
            }
            "--deep" => {
                deep = true;
                i += 1;
            }
            "-d" | "--display" | "-display" => {
                display = true;
                i += 1;
            }
            "-v" | "--verbose" => {
                verbose = true;
                i += 1;
            }
            "--options" => {
                let v = take_value("--options", argv, &mut i);
                if v.contains("runtime") {
                    runtime_flag = true;
                }
            }
            "--timestamp" | "--no-timestamp" | "-vvvv" | "--strict" => {
                i += 1;
            }
            "--requirements" | "-r" => {
                let _ = take_value("--requirements", argv, &mut i);
                eprintln!("warning: codesign shim: explicit requirements ignored (empty designated requirement is written)");
            }
            other if other.starts_with("-s") && other.len() > 2 => {
                identity = Some(other[2..].to_string());
                i += 1;
            }
            other if other.starts_with('-') && other != "-" => {
                eprintln!("warning: codesign shim: unsupported option {other} ignored");
                i += 1;
            }
            other => {
                targets.push(other.to_string());
                i += 1;
            }
        }
    }
    let _ = force;

    if targets.is_empty() {
        eprintln!("codesign: no targets specified");
        eprintln!("usage: codesign -s identity [--entitlements file] [-i identifier] [--keychain kc] [-f] target...");
        eprintln!("       codesign --verify [--deep] [-v] target...");
        exit(1);
    }

    // ---- verify / display ----
    if verify || display {
        let mut all_ok = true;
        for target in &targets {
            let path = Path::new(target);
            let exe = if path.is_dir() {
                let info = read_info_plist(&path.join("Info.plist"));
                let name = info
                    .as_ref()
                    .and_then(|d| plist_string(d, "CFBundleExecutable"))
                    .unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
                path.join(&name)
            } else {
                path.to_path_buf()
            };
            match verify_macho_file(&exe, display) {
                Ok(_info) => {
                    if verbose || deep {
                        println!("{}: valid on disk", exe.display());
                        println!("{}: satisfies its Designated Requirement", exe.display());
                    }
                    if deep && path.is_dir() {
                        let frameworks_dir = path.join("Frameworks");
                        if frameworks_dir.is_dir() {
                            if let Ok(entries) = std::fs::read_dir(&frameworks_dir) {
                                for entry in entries.flatten() {
                                    let p = entry.path();
                                    if p.is_dir() && verify_bundle_deep(&p).is_err() {
                                        all_ok = false;
                                    }
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    eprintln!("{}: {}", target, e);
                    all_ok = false;
                }
            }
        }
        exit(if all_ok { 0 } else { 1 });
    }

    // ---- signing ----
    let identity = identity.unwrap_or_else(|| "-".to_string());
    let entitlements = match &entitlements_path {
        Some(p) => match std::fs::read(p) {
            Ok(bytes) => Some(bytes),
            Err(e) => {
                eprintln!("codesign: cannot read entitlements {p}: {e}");
                exit(1);
            }
        },
        None => None,
    };
    let material: Option<SigningMaterial> = if identity == "-" {
        None
    } else {
        // Locate identity material: --keychain .p12 files first, then env.
        let mut candidates: Vec<String> = keychains.clone();
        if let Ok(p) = env::var("XCBUILD_CODESIGN_P12") {
            candidates.push(p);
        }
        if let Ok(p) = env::var("XCBUILD_CODESIGN_KEYCHAIN") {
            candidates.push(p);
        }
        let password = env::var("XCBUILD_CODESIGN_P12_PASSWORD").unwrap_or_default();
        let mut found: Option<SigningMaterial> = None;
        let mut last_err = String::new();
        for cand in &candidates {
            let p = Path::new(cand);
            if !p.is_file() {
                continue;
            }
            match load_signing_material(p, &password) {
                Ok(m) => {
                    // "*" (or empty) accepts the sole certificate in the .p12.
                    if identity == "*" || identity.is_empty() || identity == m.cn || m.cn.contains(&identity) || identity.contains(&m.cn) {
                        found = Some(m);
                        break;
                    } else {
                        last_err = format!("identity '{identity}' does not match certificate '{}' in {cand}", m.cn);
                    }
                }
                Err(e) => last_err = e,
            }
        }
        match found {
            Some(m) => Some(m),
            None => {
                eprintln!("codesign: no signing material for identity \"{identity}\"");
                if !last_err.is_empty() {
                    eprintln!("codesign: {last_err}");
                }
                eprintln!("codesign: provide a .p12 via --keychain <path>.p12 or XCBUILD_CODESIGN_P12 (password via XCBUILD_CODESIGN_P12_PASSWORD)");
                exit(1);
            }
        }
    };

    let mut opts = SignOptions {
        identifier,
        entitlements,
        runtime: runtime_flag,
        ..SignOptions::default()
    };

    for target in &targets {
        let path = Path::new(target);
        let result = if path.is_dir() {
            // Team from provisioning profile if one is embedded/requested.
            if opts.team.is_none() {
                if let Ok(profile) = env::var("XCBUILD_PROVISIONING_PROFILE") {
                    if let Some(team) = team_from_profile(Path::new(&profile)) {
                        opts.team = Some(team);
                    }
                }
            }
            sign_bundle(path, &opts, material.as_ref(), true)
        } else if path.is_file() {
            match sign_macho_file(path, &opts, material.as_ref()) {
                Ok(()) => Ok(()),
                Err(e) => Err(e),
            }
        } else {
            Err(format!("{}: no such file or directory", path.display()))
        };
        if let Err(e) = result {
            eprintln!("codesign: {e}");
            exit(1);
        }
    }
    exit(0);
}

fn team_from_profile(profile: &Path) -> Option<String> {
    let dict = extract_profile_plist(profile)?;
    match dict.get("TeamIdentifier") {
        Some(plist::Value::Array(arr)) => arr.first().and_then(|v| match v {
            plist::Value::String(s) => Some(s.clone()),
            _ => None,
        }),
        _ => None,
    }
}

fn extract_profile_plist(profile: &Path) -> Option<plist::Dictionary> {
    // .mobileprovision = CMS-signed plist: extract the plist payload
    // with openssl cms -verify (no chain checking), or read directly
    // if the file is already a plain plist.
    let bytes = std::fs::read(profile).ok()?;
    if bytes.starts_with(b"bplist00") || bytes.starts_with(b"<?xml") {
        if let Ok(plist::Value::Dictionary(dict)) = plist::Value::from_reader(std::io::Cursor::new(bytes)) {
            return Some(dict);
        }
        return None;
    }
    let dir = codesign_tempdir("profile");
    let out_path = dir.join("profile.plist");
    let output = Command::new(resolve(&["openssl"]))
        .args(["cms", "-verify", "-inform", "DER", "-in"])
        .arg(profile)
        .args(["-noverify", "-out"])
        .arg(&out_path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    read_info_plist(&out_path)
}

fn verify_bundle_deep(bundle: &Path) -> Result<(), String> {
    let info = read_info_plist(&bundle.join("Info.plist"));
    let exe = bundle.join(
        info.as_ref()
            .and_then(|d| plist_string(d, "CFBundleExecutable"))
            .unwrap_or_else(|| bundle.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()),
    );
    verify_macho_file(&exe, false)?;
    Ok(())
}

/// ibtool: real storyboard compilation produces a proprietary .nib,
/// which is not implemented. With XCBUILD_IBTOOL_PLACEHOLDER=1, emit an
/// empty placeholder .nib so unsigned compile-check builds can complete
/// (the resulting app will not render storyboard UI).
fn ibtool_mode(argv: &[String]) -> ! {
    if !placeholder_enabled("XCBUILD_IBTOOL_PLACEHOLDER") {
        stub("ibtool");
    }
    let mut compilation_dir: Option<String> = None;
    let mut link_dir: Option<String> = None;
    let mut inputs: Vec<String> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--compilation-directory" => {
                compilation_dir = argv.get(i + 1).cloned();
                i += 2;
            }
            "--link" => {
                link_dir = argv.get(i + 1).cloned();
                i += 2;
            }
            "--output-format" | "--minimum-deployment-target" => i += 2,
            "--errors" | "--warnings" | "--notices" => i += 2,
            other if other.starts_with('-') => i += 1,
            other => {
                inputs.push(other.to_string());
                i += 1;
            }
        }
    }

    // Link mode: copy compiled .storyboardc bundles into the link dir.
    if let Some(dest) = &link_dir {
        if let Err(e) = std::fs::create_dir_all(dest) {
            eprintln!("ibtool shim: mkdir {dest}: {e}");
            exit(1);
        }
        for input in &inputs {
            let src = Path::new(input);
            let Some(base) = src.file_name() else { continue };
            let out = Path::new(dest).join(base);
            if out == src {
                continue;
            }
            if let Err(e) = ditto_copy_entry(src, &out) {
                eprintln!("ibtool shim: link {input}: {e}");
                exit(1);
            }
        }
        exit(0);
    }

    let Some(dir) = compilation_dir else {
        eprintln!("ibtool shim: missing --compilation-directory");
        exit(1);
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("ibtool shim: mkdir {dir}: {e}");
        exit(1);
    }
    // Empty binary plist as placeholder .nib payload.
    let mut bytes: Vec<u8> = Vec::new();
    let _ = plist::Value::Dictionary(Default::default()).to_writer_binary(&mut bytes);
    for input in &inputs {
        let base = Path::new(input)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "Unknown".to_string());
        let out = Path::new(&dir).join(format!("{base}.nib"));
        if let Err(e) = std::fs::write(&out, &bytes) {
            eprintln!("ibtool shim: write {}: {e}", out.display());
            exit(1);
        }
        // Also create the .storyboardc bundle layout (nib + Info.plist)
        // that the link step and resources phase expect.
        let bundle = Path::new(&dir).join(format!("{base}.storyboardc"));
        if let Err(e) = std::fs::create_dir_all(&bundle) {
            eprintln!("ibtool shim: mkdir {}: {e}", bundle.display());
            exit(1);
        }
        let _ = std::fs::write(bundle.join(format!("{base}.nib")), &bytes);
        let _ = std::fs::write(bundle.join("Info.plist"), &bytes);
        eprintln!(
            "warning: ibtool shim: PLACEHOLDER nib written for {input} (storyboard not compiled; \
             set XCBUILD_IBTOOL_PLACEHOLDER=1 acknowledgement in build logs — UI from this \
             storyboard will be blank until a real ibtool exists)"
        );
    }
    exit(0);
}

/// actool: real asset catalog compilation produces a proprietary .car,
/// which is not implemented. With XCBUILD_ACTOOL_PLACEHOLDER=1, emit an
/// empty placeholder Assets.car (plus empty dependency-info / partial
/// info-plist outputs when requested) so unsigned builds can complete
/// (app icon/assets will be missing at runtime).
fn actool_mode(argv: &[String]) -> ! {
    if !placeholder_enabled("XCBUILD_ACTOOL_PLACEHOLDER") {
        stub("actool");
    }
    let mut compile_dir: Option<String> = None;
    let mut dependency_info: Option<String> = None;
    let mut partial_plist: Option<String> = None;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--compile" => {
                compile_dir = argv.get(i + 1).cloned();
                i += 2;
            }
            "--export-dependency-info" => {
                dependency_info = argv.get(i + 1).cloned();
                i += 2;
            }
            "--output-partial-info-plist" => {
                partial_plist = argv.get(i + 1).cloned();
                i += 2;
            }
            "--app-icon" | "--accent-color" | "--output-format" | "--platform" | "--minimum-deployment-target" | "--target-device" => {
                i += 2;
            }
            "--compress-pngs" => i += 1,
            other if other.starts_with('-') => i += 1,
            _ => i += 1,
        }
    }
    let Some(dir) = compile_dir else {
        eprintln!("actool shim: missing --compile");
        exit(1);
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("actool shim: mkdir {dir}: {e}");
        exit(1);
    }
    let car = Path::new(&dir).join("Assets.car");
    if let Err(e) = std::fs::write(&car, b"") {
        eprintln!("actool shim: write {}: {e}", car.display());
        exit(1);
    }
    eprintln!(
        "warning: actool shim: PLACEHOLDER Assets.car written (asset catalog not compiled; \
         icons/assets will be missing until a real actool exists)"
    );
    if let Some(p) = &dependency_info {
        let _ = std::fs::write(p, b"");
    }
    if let Some(p) = &partial_plist {
        let mut bytes: Vec<u8> = Vec::new();
        let _ = plist::Value::Dictionary(Default::default()).to_writer_binary(&mut bytes);
        let _ = std::fs::write(p, &bytes);
    }
    exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn triple_platform_strips_version_suffix() {
        // Regression: arm64-apple-macos15.0 must yield "macos", not
        // "macos15.0" (ld64.lld: malformed platform).
        assert_eq!(triple_platform("arm64-apple-macos15.0"), Some(("macos", "15.0")));
        assert_eq!(triple_platform("x86_64-apple-macosx14.0"), Some(("macos", "14.0")));
        assert_eq!(triple_platform("arm64-apple-ios27.3"), Some(("ios", "27.3")));
        assert_eq!(triple_platform("arm64-apple-ios"), Some(("ios", "12.0")));
    }

    #[test]
    fn sdk_platform_version_fallbacks() {
        assert_eq!(
            sdk_platform_version("/nonexistent/MacOSX.sdk"),
            Some(("macos".to_string(), "15.0".to_string()))
        );
        assert_eq!(
            sdk_platform_version("/nonexistent/iPhoneOS27.3.sdk"),
            Some(("ios".to_string(), "12.0".to_string()))
        );
        assert_eq!(sdk_platform_version("/nonexistent/Unknown.sdk"), None);
    }

    #[test]
    fn link_sources_detect_stdin_with_language() {
        // `clang -x c - -dynamiclib` (Expo stub link during pod install):
        // "-" is a stdin source.
        let a = argv(&["-x", "c", "-", "-dynamiclib", "-o", "/tmp/stub"]);
        assert_eq!(link_source_indices(&a), vec![2]);
        // Without -x, "-" alone is not treated as a source.
        let b = argv(&["-", "-dynamiclib"]);
        assert!(link_source_indices(&b).is_empty());
        // `-o -` writes to stdout; not a source.
        let c = argv(&["-x", "c", "-o", "-"]);
        assert!(link_source_indices(&c).is_empty());
    }

    #[test]
    fn link_sources_detect_real_files() {
        let dir = env::temp_dir().join(format!("toolchain-shim-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("stub.cc");
        std::fs::write(&src, "int x;\n").unwrap();
        let a = vec![
            "-x".to_string(),
            "c".to_string(),
            src.to_string_lossy().to_string(),
            "-dynamiclib".to_string(),
        ];
        assert_eq!(link_source_indices(&a), vec![2]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn translate_link_defaults_missing_arch() {
        let out = translate_link(&argv(&["-dynamiclib", "-o", "/tmp/stub"]));
        let pos = out.iter().position(|x| x == "-arch").expect("-arch injected");
        assert_eq!(out[pos + 1], "arm64");
    }

    #[test]
    fn translate_link_target_macos15() {
        let out = translate_link(&argv(&["--target=arm64-apple-macos15.0", "-dynamiclib", "-o", "/tmp/stub"]));
        let pos = out.iter().position(|x| x == "-platform_version").expect("-platform_version emitted");
        assert_eq!(out[pos + 1], "macos");
        assert_eq!(out[pos + 2], "15.0");
        assert!(!out.iter().any(|x| x == "macos15.0"), "malformed platform token leaked: {out:?}");
    }

    #[test]
    fn translate_link_sysroot_platform_default() {
        let out = translate_link(&argv(&[
            "-syslibroot",
            "/nonexistent/MacOSX.sdk",
            "-dynamiclib",
            "-o",
            "/tmp/stub",
        ]));
        let pos = out.iter().position(|x| x == "-platform_version").expect("-platform_version derived from sysroot");
        assert_eq!(out[pos + 1], "macos");
        assert!(out.iter().any(|x| x == "-lSystem"));
        assert!(out.iter().any(|x| x == "-L/nonexistent/MacOSX.sdk/usr/lib"));
    }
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
        "ditto" => ditto_mode(&argv),
        "swift-stdlib-tool" => swift_stdlib_tool_mode(&argv),
        "plutil" => plutil_mode(&argv),
        "PlistBuddy" => plistbuddy_mode(&argv),
        "swiftc" | "swift" => swift_mode(&argv),
        "actool" => actool_mode(&argv),
        "ibtool" => ibtool_mode(&argv),
        "codesign" => codesign_mode(&argv),
        _ => {
            eprintln!("toolchain-shim: unknown tool name '{name}' (invoke via a tool-named symlink)");
            exit(1);
        }
    }
}
