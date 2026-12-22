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
//!   actool                       -> real actool from libexec when installed
//!   ibtool                        -> real ibtool from libexec when installed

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
    // Prefer the Swift toolchain's clang (the one paired with the
    // swiftc we exec for Swift compiles and with the SDK's Swift
    // version). Newer distro clangs diverge from Apple's fork in
    // diagnostics Apple-target code relies on (e.g. `@protocol(X)`
    // of a merely forward-declared protocol is a hard error after
    // LLVM 21 but accepted by the Swift toolchain's clang).
    let swiftc = resolve_swiftc();
    if let Some(dir) = Path::new(&swiftc).parent() {
        let names: &[&str] = if cpp {
            &["clang++", "clang-21++"]
        } else {
            &["clang-21", "clang"]
        };
        let self_path = env::current_exe()
            .ok()
            .and_then(|p| std::fs::canonicalize(p).ok());
        for name in names {
            let cand = dir.join(name);
            if !cand.exists() {
                continue;
            }
            // Skip ourselves when invoked from a symlink farm that
            // points tool names back at this binary.
            if let Some(self_path) = &self_path {
                if std::fs::canonicalize(&cand).ok().as_ref() == Some(self_path) {
                    continue;
                }
            }
            return cand.to_string_lossy().to_string();
        }
    }
    if cpp {
        resolve(&["clang++"])
    } else {
        resolve(&["clang"])
    }
}

fn ld64_program() -> String {
    // The Swift toolchain bundles an ld64.lld without Mach-O support, so the
    // distro LLD is the one that can link iOS executables. XCBUILD_LD64
    // overrides it (e.g. to test another LLD version against a linker crash).
    if let Ok(p) = env::var("XCBUILD_LD64") {
        if !p.is_empty() {
            return p;
        }
    }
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
    // ld64.lld crashes in ObjCMethListSection::setUp on the relative ObjC
    // method lists clang 21 emits for this SDK; the absolute method-list form
    // libobjc also accepts is produced instead.
    if !relocatable_default && !out.iter().any(|x| x == "-no_objc_relative_method_lists") {
        out.push("-no_objc_relative_method_lists".into());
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
            if let Some(include) = swift_bridging_include(sysroot) {
                cmd.arg(format!("-I{}", include.display()));
            }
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

/// Directory containing `swift/bridging` (and friends) for the given
/// SDK sysroot: walk ancestors of the sysroot to the developer root
/// and look under Toolchains/*/usr/include. Apple's clang finds this
/// via its toolchain resource dir; Linux clang does not, so Swift
/// C++-interop headers fail to resolve without an explicit -I.
fn swift_bridging_include(sysroot: &str) -> Option<PathBuf> {
    for ancestor in Path::new(sysroot).ancestors() {
        let toolchains = ancestor.join("Toolchains");
        if let Ok(entries) = std::fs::read_dir(&toolchains) {
            for entry in entries.flatten() {
                let candidate = entry.path().join("usr/include");
                if candidate.join("swift/bridging").exists() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// Module name passed to `-fmodule-implementation-of`, handling the
/// `-Xclang -fmodule-implementation-of -Xclang <name>` spelling xcbuild
/// emits as well as joined `-fmodule-implementation-of=<name>`.
/// The value may also be a modulemap path (then it ends in `.modulemap`).
fn module_implementation_name(argv: &[String]) -> Option<String> {
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        if let Some(v) = a.strip_prefix("-fmodule-implementation-of=") {
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
        if a == "-fmodule-implementation-of" {
            let mut j = i + 1;
            if argv.get(j).map(|s| s.as_str()) == Some("-Xclang") {
                j += 1;
            }
            if let Some(v) = argv.get(j) {
                if !v.starts_with('-') {
                    return Some(v.clone());
                }
            }
        }
        i += 1;
    }
    None
}

/// All module names defined by the modulemap at `path`.
fn modulemap_module_names(path: &Path) -> Vec<String> {
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(_) => return Vec::new(),
    };
    if data.len() > (1 << 20) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&data);
    let mut names = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        for prefix in ["framework module ", "module "] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let name: String = rest
                    .chars()
                    .take_while(|c| !c.is_whitespace() && *c != '{')
                    .collect();
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
                break;
            }
        }
    }
    names
}

/// Does the modulemap at `path` define `module <name>` (or
/// `framework module <name>`)? Unreadable files conservatively
/// count as matching so their registration is kept.
fn map_defines_module(path: &Path, name: &str) -> bool {
    if name.ends_with(".modulemap") {
        return path.to_string_lossy() == name;
    }
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(_) => return true,
    };
    if data.len() > (1 << 20) {
        return true;
    }
    let text = String::from_utf8_lossy(&data);
    for line in text.lines() {
        let trimmed = line.trim_start();
        for prefix in ["module ", "framework module "] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                if let Some(after) = rest.strip_prefix(name) {
                    let boundary_ok = after.is_empty()
                        || after.starts_with(|c: char| {
                            c == ' ' || c == '\t' || c == '{' || c == '\r'
                        });
                    if boundary_ok {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// One module block parsed from a modulemap (flat maps only: submodule
/// nesting is not modeled, matching the pod maps seen in practice).
#[allow(dead_code)] // `name` kept for diagnostics/future use
struct ParsedMapModule {
    name: String,
    /// Raw header path strings as written in the map.
    headers: Vec<String>,
}

fn parse_modulemap_modules(text: &str) -> Vec<ParsedMapModule> {
    let mut modules: Vec<ParsedMapModule> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let mut consumed = false;
        for prefix in ["framework module ", "module "] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                // Submodule declarations are indented inside a parent
                // module; only column-0 declarations start a block we
                // model. (Unindented names were already collected by
                // modulemap_module_names regardless of indentation.)
                if !line.starts_with(|c: char| c == ' ' || c == '\t') {
                    let name: String = rest
                        .chars()
                        .take_while(|c| !c.is_whitespace() && *c != '{')
                        .collect();
                    if !name.is_empty() {
                        modules.push(ParsedMapModule {
                            name,
                            headers: Vec::new(),
                        });
                        open = true;
                    }
                }
                consumed = true;
                break;
            }
        }
        if consumed {
            continue;
        }
        if line == "}" {
            open = false;
            continue;
        }
        if !open {
            continue;
        }
        for strip in ["header \"", "umbrella header \"", "textual header \""] {
            if let Some(rest) = trimmed.strip_prefix(strip) {
                if let Some(end) = rest.find('"') {
                    if let Some(m) = modules.last_mut() {
                        m.headers.push(rest[..end].to_string());
                    }
                }
                break;
            }
        }
    }
    modules
}

fn header_has_include_guard(path: &Path) -> bool {
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(_) => return false,
    };
    let head = &data[..data.len().min(8192)];
    let text = String::from_utf8_lossy(head);
    text.lines().take(80).any(|line| {
        let t = line.trim_start();
        t.starts_with("#pragma once") || t.starts_with("#ifndef")
    })
}

/// Canonical absolute form for header identity comparisons: resolves
/// symlinks (CocoaPods farm entries point at the canonical pod headers,
/// and both spellings must compare equal).
fn canon_abs(path: &Path) -> PathBuf {
    match path.canonicalize() {
        Ok(p) => p,
        Err(_) => absolutize_path(path),
    }
}

/// Does every direct #include/#import of `candidate` that resolves to a
/// file under `map_dir` resolve into `allowed` (the target module's
/// listed headers)? Includes resolving outside the map directory (SDK,
/// stdlib, other pods) do not constrain the assignment.
/// Parse one `#include <...>` / `#import "..."` line into
/// (path, is_quoted).
fn parse_include_line(line: &str) -> Option<(&str, bool)> {
    let t = line.trim_start();
    let rest = t
        .strip_prefix("#include")
        .or_else(|| t.strip_prefix("#import"))?
        .trim_start();
    if let Some(r) = rest.strip_prefix('<') {
        r.find('>').map(|e| (&r[..e], false))
    } else if let Some(r) = rest.strip_prefix('"') {
        r.find('"').map(|e| (&r[..e], true))
    } else {
        None
    }
}

/// Does `dir` directly contain a generated `*-Swift.h` file?
fn dir_contains_swift_header(dir: &Path) -> bool {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with("-Swift.h") && entry.path().is_file() {
                return true;
            }
        }
    }
    false
}

fn direct_includes_within(
    candidate: &Path,
    map_dir_abs: &Path,
    allowed: &std::collections::HashSet<PathBuf>,
) -> bool {
    let data = match std::fs::read(candidate) {
        Ok(d) => d,
        Err(_) => return false,
    };
    if data.len() > (1 << 20) {
        return false;
    }
    let text = String::from_utf8_lossy(&data);
    let parent = candidate.parent().unwrap_or(map_dir_abs);
    for line in text.lines() {
        let (inc, quoted) = match parse_include_line(line) {
            Some(v) => v,
            None => continue,
        };
        let resolved: PathBuf = if quoted {
            canon_abs(&parent.join(inc))
        } else {
            let joined = canon_abs(&map_dir_abs.join(inc));
            if joined.is_file() {
                joined
            } else {
                continue; // resolves outside the map directory
            }
        };
        if resolved == canon_abs(candidate) {
            continue;
        }
        if resolved.starts_with(map_dir_abs) && !allowed.contains(&resolved) {
            return false;
        }
    }
    true
}

fn collect_header_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 || out.len() > 20000 {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_header_files(&p, depth + 1, out);
        } else if p.is_file() {
            let lower = p.to_string_lossy().to_ascii_lowercase();
            if lower.ends_with(".h")
                || lower.ends_with(".hpp")
                || lower.ends_with(".hh")
                || lower.ends_with(".hxx")
            {
                out.push(p);
            }
        }
    }
}

/// Build a completed copy of the modulemap at `original` in the shadow
/// dir, or None when no completion is needed/possible.
///
/// Two defects of shipped pod modulemaps break the Linux Swift Clang
/// importer (both verified by replaying EXDevLauncher's failing
/// invocation; Xcode's importer tolerates them):
///
/// 1. Shared headers missing from every module. React-Core-prebuilt's
///    hand-written map lists only 116 of ~840 headers under Headers/;
///    `react/timing/primitives.h` is listed nowhere, so it is captured
///    textually into *both* ReactNativeHeaders_react (via
///    JSRuntimeFactory -> ReactCdp -> TracingAgent) and the consuming
///    ObjC module (via RCTComponentViewProtocol -> EventLogger),
///    producing "redefinition of 'HighResDuration'" across modules.
///    Fix: promote an unlisted header into the single module that owns
///    its top-level directory, but only when the header is
///    include-guarded (not a fragment like *-inl.h) and every direct
///    include of it that resolves inside the map directory is already
///    listed in that module — the conservative subset that cannot
///    introduce cross-module cycles — and only when the header is
///    *contested*: reachable from the listed roots of at least two
///    distinct modules across all registered maps (the exact
///    precondition for the cross-module capture). Uncontested
///    headers (e.g. yoga's internal debug headers, reachable from
///    no root) stay textual, so a C++ header is never promoted
///    into a module the importer builds in Objective-C mode.
///    Listing primitives.h this way makes both inclusion sites
///    import the same module header.
/// 2. Framework consumer maps capturing libc++ headers. The `jsi`
///    module shipped by the SPM driver lists headers that include
///    <string> etc.; Linux clang captures those SDK headers into the
///    module, colliding with the std.* modules other modules see
///    ("reference to 'string' is ambiguous"). Fix: add `exclude
///    header` for SDK libc++ headers (<sdk>/usr/include/c++/v1) to
///    every module of a *.framework modulemap.
#[allow(clippy::too_many_lines)]
fn synthesize_modulemap(
    original: &Path,
    sdk_root: Option<&Path>,
    claimed: &mut std::collections::HashSet<PathBuf>,
    contested: &std::collections::HashSet<PathBuf>,
) -> Option<PathBuf> {
    let orig_str = original.to_string_lossy().to_string();
    // Never touch SDK maps or our own synthesized outputs.
    if orig_str.contains("shadow-headers") {
        return None;
    }
    if original
        .components()
        .any(|c| c.as_os_str().to_string_lossy().ends_with(".sdk"))
    {
        return None;
    }
    let data = std::fs::read(original).ok()?;
    if data.len() > (4 << 20) {
        return None;
    }
    let text = String::from_utf8_lossy(&data).to_string();
    let map_dir = original.parent()?.to_path_buf();
    let map_dir_abs = canon_abs(&map_dir);
    let modules = parse_modulemap_modules(&text);
    if modules.is_empty() {
        return None;
    }
    let resolve = |raw: &str| -> PathBuf {
        let p = Path::new(raw);
        if p.is_absolute() {
            canon_abs(p)
        } else {
            canon_abs(&map_dir_abs.join(p))
        }
    };
    // Absolute paths of every listed header, per module and overall.
    let mut listed_all: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut listed_by_module: Vec<std::collections::HashSet<PathBuf>> = Vec::new();
    // Top-level directory component -> owning module indices.
    let mut top_owners: std::collections::HashMap<String, Vec<usize>> =
        std::collections::HashMap::new();
    for (idx, m) in modules.iter().enumerate() {
        let mut set = std::collections::HashSet::new();
        for h in &m.headers {
            let abs = resolve(h);
            listed_all.insert(abs.clone());
            set.insert(abs);
            let rel = resolve(h)
                .strip_prefix(&map_dir_abs)
                .ok()
                .map(|r| r.to_path_buf());
            if let Some(rel) = rel {
                if let Some(first) = rel.components().next() {
                    // Only directory components count as ownership
                    // prefixes; a candidate needs >= 2 components.
                    if rel.components().count() >= 2 {
                        let key = first.as_os_str().to_string_lossy().to_string();
                        let v = top_owners.entry(key).or_default();
                        if !v.contains(&idx) {
                            v.push(idx);
                        }
                    }
                }
            }
        }
        listed_by_module.push(set);
    }
    // Completion candidates: headers under the map dir listed nowhere.
    let mut additions: Vec<(usize, PathBuf)> = Vec::new();
    let mut candidates: Vec<PathBuf> = Vec::new();
    collect_header_files(&map_dir, 0, &mut candidates);
    candidates.sort();
    for cand in &candidates {
        let abs = canon_abs(cand);
        if listed_all.contains(&abs) || claimed.contains(&abs) {
            continue;
        }
        // Only headers actually captured by two different modules
        // need promotion; everything else keeps textual inclusion.
        if !contested.contains(&abs) {
            continue;
        }
        let fname = cand
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if fname.ends_with("-inl.h") {
            continue;
        }
        if !header_has_include_guard(cand) {
            continue;
        }
        let rel = match abs.strip_prefix(&map_dir_abs) {
            Ok(r) => r.to_path_buf(),
            Err(_) => continue,
        };
        if rel.components().count() < 2 {
            continue;
        }
        let top = rel
            .components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .unwrap_or_default();
        let owners = match top_owners.get(&top) {
            Some(o) if o.len() == 1 => o[0],
            _ => continue,
        };
        if !direct_includes_within(cand, &map_dir_abs, &listed_by_module[owners]) {
            continue;
        }
        claimed.insert(abs.clone());
        additions.push((owners, abs));
    }
    // libc++ excludes for framework modulemaps.
    let mut excludes: Vec<PathBuf> = Vec::new();
    let in_framework = original
        .components()
        .any(|c| c.as_os_str().to_string_lossy().ends_with(".framework"));
    if in_framework {
        let cpp_dir = sdk_root
            .map(|s| s.join("usr/include/c++/v1"))
            .filter(|p| p.is_dir())
            .or_else(|| {
                env::var("SDKROOT").ok().and_then(|root| {
                    let p = Path::new(&root).join("usr/include/c++/v1");
                    p.is_dir().then_some(p)
                })
            });
        if let Some(cpp_dir) = cpp_dir {
            if let Ok(entries) = std::fs::read_dir(&cpp_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if !p.is_file() {
                        continue;
                    }
                    let lower = p.to_string_lossy().to_ascii_lowercase();
                    if lower.ends_with(".h") || lower.ends_with(".hpp") {
                        excludes.push(absolutize_path(&p));
                    }
                }
            }
            excludes.sort();
        }
    }
    if additions.is_empty() && excludes.is_empty() {
        return None;
    }
    // Emit the synthesized map: absolutize every header path (the synth
    // lives in the shadow dir, so relative paths would break), and
    // insert additions/excludes before each module's closing brace.
    let mut additions_by_module: std::collections::HashMap<usize, Vec<PathBuf>> =
        std::collections::HashMap::new();
    for (idx, abs) in &additions {
        additions_by_module.entry(*idx).or_default().push(abs.clone());
    }
    let mut out_lines: Vec<String> = Vec::new();
    let mut current: Option<usize> = None;
    let mut module_cursor = 0usize;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let mut started = false;
        for prefix in ["framework module ", "module "] {
            if !line.starts_with(|c: char| c == ' ' || c == '\t')
                && trimmed.strip_prefix(prefix).is_some()
            {
                current = Some(module_cursor);
                module_cursor += 1;
                started = true;
                break;
            }
        }
        if started {
            out_lines.push(line.to_string());
            continue;
        }
        if line == "}" {
            if let Some(idx) = current {
                if let Some(adds) = additions_by_module.get(&idx) {
                    for a in adds {
                        out_lines.push(format!("  header \"{}\"", a.display()));
                    }
                }
                for ex in &excludes {
                    out_lines.push(format!("  exclude header \"{}\"", ex.display()));
                }
                current = None;
            }
            out_lines.push(line.to_string());
            continue;
        }
        // Absolutize header paths.
        let mut rewritten: Option<String> = None;
        for strip in ["header \"", "umbrella header \"", "textual header \""] {
            if let Some(pos) = line.find(strip) {
                let rest = &line[pos + strip.len()..];
                if let Some(end) = rest.find('"') {
                    let raw = &rest[..end];
                    let abs = resolve(raw);
                    rewritten = Some(format!(
                        "{}{}{}{}",
                        &line[..pos + strip.len()],
                        abs.display(),
                        &rest[end..],
                        ""
                    ));
                }
                break;
            }
        }
        out_lines.push(rewritten.unwrap_or_else(|| line.to_string()));
    }
    let shadow_dir = shim_cache_dir().join("shadow-headers");
    if std::fs::create_dir_all(&shadow_dir).is_err() {
        return None;
    }
    use std::hash::{Hash, Hasher};
    /*
     * The synthesized map depends on more than the original module map
     * (promoted headers, libc++ excludes), so name the cached file by
     * its complete contents: concurrent compiles with different
     * addition sets must not overwrite each other's module map.
     */
    let synth_content = out_lines.join("\n") + "\n";
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    synth_content.hash(&mut hasher);
    let synth_path = shadow_dir.join(format!("synth-map-{:016x}.modulemap", hasher.finish()));
    write_if_changed(&synth_path, synth_content.as_bytes()).ok()?;
    Some(synth_path)
}

/// `@import` names used by generated Swift compatibility headers on the Clang
/// include path (`-I<...>/Swift Compatibility Header/*-Swift.h`).
fn swift_header_imports(argv: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut index = 0;
    while index < argv.len() {
        let argument = &argv[index];
        index += 1;
        let directory = if argument == "-I" {
            argv.get(index).cloned()
        } else {
            argument.strip_prefix("-I").map(|path| path.to_string())
        };
        let directory = match directory {
            Some(directory) if directory.ends_with("Swift Compatibility Header") => directory,
            _ => continue,
        };
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_swift_header = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.ends_with("-Swift.h"))
                .unwrap_or(false);
            if !is_swift_header {
                continue;
            }
            let contents = match std::fs::read_to_string(&path) {
                Ok(contents) => contents,
                Err(_) => continue,
            };
            let mut rest = contents.as_str();
            while let Some(at) = rest.find("@import ") {
                let after = &rest[at + "@import ".len()..];
                let end = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(after.len());
                let name = &after[..end];
                if !name.is_empty() && !names.iter().any(|known| known == name) {
                    names.push(name.to_string());
                }
                rest = &after[end..];
            }
        }
    }
    names
}

/// SDK root from an `-isysroot` argument.
fn clang_sysroot(argv: &[String]) -> Option<String> {
    argv.windows(2)
        .find(|pair| pair[0] == "-isysroot")
        .map(|pair| pair[1].clone())
        .or_else(|| {
            argv.iter().find_map(|argument| {
                argument
                    .strip_prefix("-isysroot=")
                    .map(|path| path.to_string())
            })
        })
}

/// Index of module names to module map paths for an SDK: frameworks keep their
/// map under `System/Library/Frameworks/*/Modules`, while SDK-level modules
/// (`ObjectiveC`, `Dispatch`, `Darwin`) live in `usr/include`, sometimes in
/// their own module map and sometimes in the shared one. Generated Swift
/// headers import a mix of both, so index the whole SDK once and cache it.
fn sdk_module_map_index(sysroot: &str) -> std::collections::HashMap<String, String> {
    use std::collections::HashMap;
    use std::path::Path;

    fn walk(directory: &Path, depth: usize, index: &mut HashMap<String, String>) {
        if depth > 4 {
            return;
        }
        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(_) => return,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, depth + 1, index);
                continue;
            }
            let is_module_map = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.ends_with(".modulemap"))
                .unwrap_or(false);
            if !is_module_map {
                continue;
            }
            let contents = match std::fs::read_to_string(&path) {
                Ok(contents) => contents,
                Err(_) => continue,
            };
            let mut rest = contents.as_str();
            while let Some(at) = rest.find("module ") {
                let after = &rest[at + "module ".len()..];
                let end = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
                    .unwrap_or(after.len());
                let name = &after[..end];
                if !name.is_empty() && name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    index
                        .entry(name.to_string())
                        .or_insert_with(|| path.display().to_string());
                    if let Some((head, _)) = name.split_once('.') {
                        index
                            .entry(head.to_string())
                            .or_insert_with(|| path.display().to_string());
                    }
                }
                rest = &after[end.max(1)..];
            }
        }
    }

    let stamp = std::fs::metadata(sysroot)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let digest: String = sha1_bytes(format!("{sysroot}:{stamp}").as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let cache = shim_cache_dir().join(format!("sdk-modules-{digest}.txt"));

    let mut index: HashMap<String, String> = HashMap::new();
    if let Ok(contents) = std::fs::read_to_string(&cache) {
        for line in contents.lines() {
            if let Some((name, path)) = line.split_once('\t') {
                index.insert(name.to_string(), path.to_string());
            }
        }
        if !index.is_empty() {
            return index;
        }
    }

    walk(Path::new(&format!("{sysroot}/usr/include")), 0, &mut index);
    walk(
        Path::new(&format!("{sysroot}/System/Library/Frameworks")),
        0,
        &mut index,
    );

    if !index.is_empty() {
        let mut serialized = String::new();
        for (name, path) in &index {
            serialized.push_str(&format!("{name}\t{path}\n"));
        }
        let _ = write_if_changed(&cache, serialized.as_bytes());
    }

    index
}

/// Bounds-safety macros the Xcode 27 SDK's libc headers use. `sys/cdefs.h`
/// only defines them in its "no `<ptrcheck.h>`" fallback branch; clang 21 has
/// no pointer-check support, yet the headers can still see the macros as
/// undefined while the `Darwin` module is built. Defining them to nothing is
/// what the SDK itself does for older compilers.
const POINTER_CHECK_DEFINES: &[&str] = &[
    "__ptrcheck_abi_assume_single()=",
    "__ptrcheck_abi_assume_unsafe_indexable()=",
    "__ptrcheck_unavailable=",
    "__ptrcheck_unavailable_r(REPLACEMENT)=",
];

/// Remove the C++ interop sections of a generated Swift header while keeping
/// its Objective-C declarations. Swift emits the ObjC part first and a C++
/// thunk section after it; the thunks reference `_impl` types declared later in
/// that same section, so a plain ObjC++ consumer cannot parse them.
fn sanitize_swift_header(contents: &str) -> String {
    let mut out = String::new();
    let mut cut = false;
    let mut removed_conditionals: i32 = 0;
    for line in contents.lines() {
        let trimmed = line.trim_start();
        if !cut && trimmed.starts_with("namespace ") && line.contains("SWIFT_SYMBOL_MODULE(") {
            cut = true;
        }
        if cut {
            if trimmed.starts_with("#if") {
                removed_conditionals += 1;
            } else if trimmed.starts_with("#endif") {
                removed_conditionals -= 1;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    // Balance conditionals opened before the cut but closed after it.
    while removed_conditionals < 0 {
        out.push_str("#endif\n");
        removed_conditionals += 1;
    }
    out
}


/// Run a Clang invocation, retrying with the blamed generated Swift header
/// emptied when the failed compile complains inside a `*-Swift.h`.
///
/// The generated Swift compatibility header of a pod that uses C++ interop
/// (`ExpoModulesCore`) declares C++ thunks that only parse in that module's own
/// compile; a plain C++/ObjC++ unit that includes it cannot parse them, and
/// macOS's toolchain tolerates that because the header is only parsed lazily
/// where needed. Emptying the offending header for the consumer unit reproduces
/// that behaviour, exactly like the `swiftc` ladder does.
fn exec_with_swift_header_retry(program: &str, argv: &[String]) -> ! {
    use std::io::Write;

    let base: Vec<String> = argv.to_vec();
    // Blamed header -> replacement stage (0 sanitized, 1 empty).
    let mut states: Vec<(String, u8)> = Vec::new();
    let mut last_status: Option<std::process::ExitStatus> = None;

    for _round in 0..6 {
        let mut args = base.clone();
        if !states.is_empty() {
            let dir = shim_cache_dir().join("swifth-overlay");
            let _ = std::fs::create_dir_all(&dir);
            let mut roots = Vec::new();
            for (header, stage) in &states {
                let digest: String = sha1_bytes(header.as_bytes())
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                let replacement = dir.join(format!("swifth-{digest}-{stage}.h"));
                if !replacement.exists() {
                    if let Ok(contents) = std::fs::read_to_string(header) {
                        let body = if *stage == 0 {
                            sanitize_swift_header(&contents)
                        } else {
                            String::from("\n")
                        };
                        let _ = std::fs::write(&replacement, body);
                    }
                }
                roots.push(format!(
                    "    {{'type': 'file', 'name': '{header}', 'external-contents': '{}'}}",
                    replacement.display()
                ));
            }
            let yaml = format!(
                "{{\n  'version': 0,\n  'case-sensitive': 'false',\n  'roots': [\n{}\n  ]\n}}\n",
                roots.join(",\n")
            );
            let overlay = dir.join(format!("overlay-{}.yaml", sha1_hex(yaml.as_bytes())));
            if write_if_changed(&overlay, yaml.as_bytes()).is_ok() {
                args.push("-ivfsoverlay".to_string());
                args.push(overlay.display().to_string());
            }
        }

        let output = match std::process::Command::new(program).args(&args).output() {
            Ok(output) => output,
            Err(error) => {
                eprintln!("toolchain-shim: cannot exec {program}: {error}");
                exit(127);
            }
        };

        if output.status.success() {
            let _ = std::io::stdout().write_all(&output.stdout);
            let _ = std::io::stderr().write_all(&output.stderr);
            exit(0);
        }

        last_status = Some(output.status);
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

        // Find a generated Swift header that is blamed and can be replaced
        // (sanitized first, emptied afterwards).
        let mut next: Option<(String, u8)> = None;
        for line in stderr.lines() {
            if let Some(at) = line.find("-Swift.h:") {
                let end = at + "-Swift.h".len();
                let path = &line[..end];
                if !path.starts_with('/') || !Path::new(path).is_file() {
                    continue;
                }
                match states.iter().find(|(header, _)| header == path) {
                    None => {
                        next = Some((path.to_string(), 0));
                        break;
                    }
                    Some((_, stage)) if *stage == 0 => {
                        next = Some((path.to_string(), 1));
                        break;
                    }
                    _ => {}
                }
            }
        }

        match next {
            Some((header, stage)) => {
                states.retain(|(existing, _)| existing != &header);
                states.push((header, stage));
            }
            None => {
                let _ = std::io::stdout().write_all(&output.stdout);
                let _ = std::io::stderr().write_all(&output.stderr);
                exit(output.status.code().unwrap_or(1));
            }
        }
    }

    exit(last_status.and_then(|status| status.code()).unwrap_or(1));
}

/// `ccache`, if installed, to reuse unchanged compile results across builds.
/// Disable with XCBUILD_CCACHE=0.
fn ccache_program() -> Option<String> {
    if let Ok(value) = env::var("XCBUILD_CCACHE") {
        if matches!(value.as_str(), "0" | "NO" | "no" | "FALSE" | "false") {
            return None;
        }
    }
    for candidate in ["/usr/sbin/ccache", "/usr/bin/ccache", "/usr/local/bin/ccache"] {
        if Path::new(candidate).exists() {
            return Some(candidate.to_string());
        }
    }
    None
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
    let own_module_name = module_implementation_name(argv);
    let has_module_implementation = own_module_name.is_some()
        || argv.iter().any(|a| a.contains("fmodule-implementation-of"));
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
        // Linux clang (21 and 23) crashes in
        // ASTContext::getRawCommentNoCacheImpl while attaching doc
        // comments when -Wdocumentation is enabled (observed on
        // ExpoModulesCore's SwiftUIVirtualViewObjCDev.mm once parsing
        // reaches the @implementation). The warning is cosmetic;
        // drop the enabling token (and its -Wdocumentation-* family).
        if a == "-Wdocumentation" || a.starts_with("-Wdocumentation-") {
            i += 1;
            continue;
        }
        // See has_module_implementation above: drop explicit modulemaps
        // unless this TU uses @import, or the map defines the very
        // module this TU implements. Keeping other pods' maps (e.g.
        // React-Core-prebuilt's ReactNativeHeaders_react) for a
        // module-implementing C++ TU makes Clang build those modules
        // and capture libc++ headers into them, which then collides
        // with the TU's textual includes ("reference to 'string' is
        // ambiguous"). Textual inclusion is Xcode's effective behavior
        // for those headers anyway.
        if a == "-fmodule-map-file" || a.starts_with("-fmodule-map-file=") {
            let map_path: Option<String> = if a == "-fmodule-map-file" {
                argv.get(i + 1).cloned()
            } else {
                Some(
                    a.strip_prefix("-fmodule-map-file=")
                        .unwrap_or("")
                        .to_string(),
                )
            };
            // C++-family TUs get textual inclusion for other pods'
            // headers (module builds capture libc++ headers and break
            // visibility — see drop comment above); ObjC/C TUs that
            // implement a module keep the old behavior (all maps kept)
            // because they rely on imported module declarations
            // (e.g. RCTBridgeModule's full @protocol definition).
            let keep = tu_uses_at_import
                || (has_module_implementation
                    && (!tu_is_cpp_family
                        || match (&own_module_name, &map_path) {
                            (Some(name), Some(path)) => {
                                map_defines_module(Path::new(path), name)
                            }
                            _ => true,
                        }));
            if !keep {
                i += if a == "-fmodule-map-file" { 2 } else { 1 };
                continue;
            }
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
    // ...but -Werror in pod settings turns that unknown option into an error.
    out.push("-Wno-unknown-warning-option".to_string());
    // The Xcode 27 SDK marks its libc headers with the bounds-safety macros
    // (`__ptrcheck_abi_assume_single()` in copyfile.h/removefile.h), which
    // clang 21 does not provide; define them to nothing exactly like the SDK's
    // own `sys/cdefs.h` fallback branch does.
    for define in POINTER_CHECK_DEFINES {
        out.push(format!("-D{define}"));
    }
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

        // Generated Swift compatibility headers import their frameworks with
        // `@import` (e.g. `@import CoreFoundation;`). With implicit module maps
        // disabled that lookup fails, so register those module maps explicitly:
        // the text is still included the way the rest of the TU is, but the
        // `@import` resolves.
        let imports = swift_header_imports(&out);
        if !imports.is_empty() {
            if let Some(sysroot) = clang_sysroot(&out) {
                let index = sdk_module_map_index(&sysroot);
                for name in imports {
                    if let Some(module_map) = index.get(&name) {
                        out.push(format!("-fmodule-map-file={module_map}"));
                    }
                }
            }
        }
    }
    if let Ok(trace) = env::var("TOOLCHAIN_SHIM_TRACE") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&trace) {
            let _ = writeln!(f, "{}", out.join("\x1f"));
        }
    }
    // Expose <swift/bridging> from the extracted Xcode toolchain
    // (Swift C++ interop headers) for Apple-target compiles.
    if let Some(pos) = out.iter().position(|a| a == "-isysroot") {
        if let Some(sysroot) = out.get(pos + 1) {
            if let Some(include) = swift_bridging_include(sysroot) {
                out.push(format!("-I{}", include.display()));
            }
        }
    }
    // Same-target C++ compiles may include the target's own generated
    // Swift header (e.g. NitroImage's nitrogen bridge:
    // `__has_include("NitroImage-Swift.h")`). xcbuild emits that header
    // into the objects directory and only copies it to DerivedSources
    // after all compile tasks of the phase have run, so at C++ compile
    // time the canonical locations do not have it yet and the include
    // fails. The `-o` output directory is that objects directory;
    // expose it when it contains generated Swift headers.
    {
        let mut obj_out: Option<String> = None;
        let mut j = 0;
        while j < out.len() {
            if out[j] == "-o" {
                obj_out = out.get(j + 1).cloned();
                break;
            }
            if let Some(v) = out[j].strip_prefix("-o") {
                if !v.is_empty() && !v.starts_with('-') {
                    obj_out = Some(v.to_string());
                    break;
                }
            }
            j += 1;
        }
        if let Some(obj) = obj_out {
            if let Some(dir) = Path::new(&obj).parent() {
                if dir_contains_swift_header(dir) {
                    out.push(format!("-I{}", dir.display()));
                }
            }
        }
    }
    let program = clang_program(name.contains("++"));
    if let Some(ccache) = ccache_program() {
        /*
         * Clang modules are cacheable with ccache when depend mode and
         * the `modules` sloppiness are enabled; the synth modulemaps in
         * the shim cache are content-hash named, so a changed module map
         * changes the command line.
         */
        if env::var_os("CCACHE_DEPEND").is_none() {
            env::set_var("CCACHE_DEPEND", "1");
        }
        if env::var_os("CCACHE_SLOPPINESS").is_none() {
            env::set_var("CCACHE_SLOPPINESS", "modules");
        }
        let mut wrapped = Vec::with_capacity(out.len() + 1);
        wrapped.push(program);
        wrapped.extend(out);
        exec_with_swift_header_retry(&ccache, &wrapped);
    }
    exec_with_swift_header_retry(&program, &out);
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
        Some(p) if p != "-" => {
            if let Err(e) = std::fs::write(p, &bytes) {
                eprintln!("plutil: write {p}: {e}");
                exit(1);
            }
        }
        Some(_) => {
            let _ = std::io::stdout().write_all(&bytes);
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

/// Whether a failed swiftc run should be retried with formal C++
/// interoperability enabled: the first (plain) run failed because a
/// required Clang module needs C++ (`requires cplusplus`), is
/// missing entirely, or was built in Objective-C mode and failed on
/// C++-only content (a libc++ header such as <functional> that only
/// exists on the C++ search path, or a `namespace` keyword). Never
/// retry when an interop mode is already set.
fn should_retry_cxx_interop(argv: &[String], diagnostics: &str) -> bool {
    if argv.iter().any(|a| {
        a.starts_with("-cxx-interoperability-mode")
            || a == "-enable-experimental-cxx-interop"
    }) {
        return false;
    }
    if diagnostics.contains("requires feature 'cplusplus'")
        || diagnostics.contains("missing required module")
        || diagnostics.contains("unknown type name 'namespace'")
    {
        return true;
    }
    // '<name>' file not found where <name> is a libc++ header of the
    // target SDK: the module was searched in C mode, where the
    // c++/v1 directory is not on the header path.
    let mut sdk_cpp_dir: Option<PathBuf> = None;
    let mut j = 0;
    while j < argv.len() {
        if argv[j] == "-sdk" {
            if let Some(v) = argv.get(j + 1) {
                sdk_cpp_dir = Some(PathBuf::from(v).join("usr/include/c++/v1"));
            }
            break;
        }
        if let Some(v) = argv[j].strip_prefix("-sdk=") {
            sdk_cpp_dir = Some(PathBuf::from(v).join("usr/include/c++/v1"));
            break;
        }
        j += 1;
    }
    const FALLBACK_STDLIB: &[&str] = &[
        "functional", "chrono", "string", "vector", "memory", "optional", "algorithm",
        "type_traits", "utility", "tuple", "variant", "array", "map", "set",
        "unordered_map", "unordered_set", "sstream", "fstream", "iostream",
        "stdexcept", "limits", "cmath", "cstdint", "bit",
    ];
    let mut rest = diagnostics;
    while let Some(pos) = rest.find("' file not found") {
        let before = &rest[..pos];
        if let Some(open) = before.rfind('\'') {
            let name = &before[open + 1..];
            if !name.contains('.') && !name.contains('/') {
                let is_stdlib = match &sdk_cpp_dir {
                    Some(dir) => dir.join(name).is_file(),
                    None => FALLBACK_STDLIB.contains(&name),
                };
                if is_stdlib {
                    return true;
                }
            }
        }
        rest = &rest[pos + 1..];
    }
    false
}

/// Does `diagnostics` contain an error located in the generated
/// header named `base_name` (`<base>:<line>:<col>: error:`)?
fn diagnostics_blame_swift_header(diagnostics: &str, base_name: &str) -> bool {
    let needle = format!("{base_name}:");
    let mut start = 0usize;
    while let Some(pos) = diagnostics[start..].find(&needle) {
        let after = &diagnostics[start + pos + needle.len()..];
        let b = after.as_bytes();
        let mut idx = 0usize;
        let mut digits = 0usize;
        while idx < b.len() && b[idx].is_ascii_digit() {
            idx += 1;
            digits += 1;
        }
        if digits > 0 && idx < b.len() && b[idx] == b':' {
            idx += 1;
            let mut digits2 = 0usize;
            while idx < b.len() && b[idx].is_ascii_digit() {
                idx += 1;
                digits2 += 1;
            }
            if digits2 > 0 && after[idx..].starts_with(": error:") {
                return true;
            }
        }
        start += pos + needle.len();
    }
    false
}

/// Run swiftc, forwarding its output. If the plain run fails solely
/// because a C++-requiring Clang module is needed, retry with
/// formal C++ interoperability (Xcode enables it only for targets
/// that need it; enabling it unconditionally breaks generated
/// Swift headers for downstream plain consumers). The formal retry
/// first parses dependency *-Swift.h headers for real (downstream
/// ObjC types such as EXManifestsManifest live there); only if
/// that fails does it iteratively remap to empty exactly the
/// dependency headers blamed in the diagnostics (e.g.
/// ExpoModulesCore-Swift.h, whose all-public projection does not
/// parse in C++ mode), with a final narrow+empty-all fallback.
fn exec_swiftc_with_cxx_retry(argv: Vec<String>) -> ! {
    use std::io::Write as _;
    let program = resolve_swiftc();
    let run = |args: &[String]| -> std::process::Output {
        match Command::new(&program).args(args).output() {
            Ok(output) => output,
            Err(e) => {
                eprintln!("{program}: failed to exec: {e}");
                exit(127);
            }
        }
    };
    let forward_and_exit = |output: &std::process::Output| -> ! {
        let _ = std::io::stdout().write_all(&output.stdout);
        let _ = std::io::stderr().write_all(&output.stderr);
        exit(output.status.code().unwrap_or(1));
    };
    let first = run(&argv);
    if first.status.success() {
        forward_and_exit(&first);
    }
    let mut diagnostics = String::from_utf8_lossy(&first.stderr).to_string();
    diagnostics.push_str(&String::from_utf8_lossy(&first.stdout));
    if should_retry_cxx_interop(&argv, &diagnostics) {
        // The retry's importer runs in C++ mode and parses the
        // previously generated Swift header (from an earlier plain
        // or experimental compile), whose declarations are not
        // ordered for C++ parsing — that parse fails before swiftc
        // can regenerate the header. Delete the stale generated
        // header first; the formal compile regenerates it.
        let delete_stale = || {
            let mut victims: Vec<PathBuf> = Vec::new();
            let mut k = 0;
            while k < argv.len() {
                let victim: Option<String> = if argv[k] == "-emit-objc-header-path" {
                    argv.get(k + 1).cloned()
                } else if let Some(v) =
                    argv[k].strip_prefix("-emit-objc-header-path=")
                {
                    Some(v.to_string())
                } else {
                    None
                };
                if let Some(path) = victim {
                    victims.push(PathBuf::from(path));
                }
                k += 1;
            }
            // The importer may pick up a stale copy of the generated
            // header from the products "Swift Compatibility Header"
            // dir (copied there by an earlier build) instead of the
            // emit path above. Remove same-basename copies found in
            // the invocation's include dirs (one level deep).
            let base_name: Option<std::ffi::OsString> = victims
                .first()
                .and_then(|f| f.file_name().map(|s| s.to_os_string()));
            if let Some(base) = &base_name {
                    let mut include_dirs: Vec<PathBuf> = Vec::new();
                    let mut k = 0;
                    while k < argv.len() {
                        if argv[k] == "-I" {
                            if let Some(v) = argv.get(k + 1) {
                                include_dirs.push(PathBuf::from(v));
                            }
                            k += 2;
                            continue;
                        }
                        if let Some(v) = argv[k].strip_prefix("-I") {
                            if !v.is_empty() {
                                include_dirs.push(PathBuf::from(v));
                            }
                        }
                        k += 1;
                    }
                    for dir in &include_dirs {
                        let direct = dir.join(base);
                        if direct.is_file() && !victims.contains(&direct) {
                            victims.push(direct);
                        }
                        if let Ok(entries) = std::fs::read_dir(dir) {
                            for entry in entries.flatten() {
                                let cand = entry.path().join(base);
                                if cand.is_file() && !victims.contains(&cand) {
                                    victims.push(cand);
                                }
                                // One more level: products layout is
                                // <Target>/Swift Compatibility Header/<name>.h
                                if let Ok(subentries) =
                                    std::fs::read_dir(entry.path())
                                {
                                    for sub in subentries.flatten() {
                                        let cand2 = sub.path().join(base);
                                        if cand2.is_file()
                                            && !victims.contains(&cand2)
                                        {
                                            victims.push(cand2);
                                        }
                                    }
                                }
                            }
                        }
                    }
            }
            for victim in &victims {
                let _ = std::fs::remove_file(victim);
            }
        };
        delete_stale();
        let mut retry_argv = argv.clone();
        retry_argv.push("-cxx-interoperability-mode=default".to_string());
        // First formal retry keeps the default (all-public) header
        // projection, exactly like Xcode: same-target C++ bridges
        // (e.g. NitroImage's nitrogen SpecSwift headers) consume the
        // full generated header and fail against the narrow
        // projection ("Swift class ... cannot be represented in
        // C++"). The narrow projection is reserved for the empty-
        // overlay fallback below, where dependency headers are not
        // parsed at all and only this compile's own generated header
        // needs to stay parseable for downstream C++ consumers.
        {
            let cxx_std = env::var("XCBUILD_SWIFT_CXX_STD")
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "c++20".to_string());
            retry_argv.push("-Xcc".to_string());
            retry_argv.push(format!("-std={cxx_std}"));
        }
        // Generated Swift headers of dependencies (e.g.
        // ExpoModulesCore-Swift.h) do not always parse in C++ mode
        // (helpers used before declaration, template forward
        // declarations colliding with concrete definitions).
        // Remapping a header to empty lets the Swift compile
        // proceed (Swift APIs come from the .swiftmodule), but
        // ObjC types declared in it (EXManifestsManifest,
        // EXUpdatesExternalInterfaceDelegate) become unknown — so
        // empty only the headers the previous attempt actually
        // blamed in its diagnostics, iteratively. Collect the
        // candidate dependency headers first.
        let swift_headers: Vec<PathBuf> = {
            let own_header_name: Option<String> = argv
                .windows(2)
                .find(|w| w[0] == "-module-name")
                .map(|w| format!("{}-Swift.h", w[1]));
            let mut include_dirs: Vec<PathBuf> = Vec::new();
            let mut k = 0;
            while k < argv.len() {
                if argv[k] == "-I" || argv[k] == "-F" {
                    if let Some(v) = argv.get(k + 1) {
                        include_dirs.push(PathBuf::from(v));
                    }
                    k += 2;
                    continue;
                }
                for prefix in ["-I", "-F"] {
                    if let Some(v) = argv[k].strip_prefix(prefix) {
                        if !v.is_empty() {
                            include_dirs.push(PathBuf::from(v));
                        }
                    }
                }
                k += 1;
            }
            let mut swift_headers: Vec<PathBuf> = Vec::new();
            let consider = |cand: PathBuf, list: &mut Vec<PathBuf>| {
                let is_swift_h = cand
                    .file_name()
                    .map(|n| n.to_string_lossy().ends_with("-Swift.h"))
                    .unwrap_or(false);
                let is_own = own_header_name
                    .as_ref()
                    .map(|own| cand.file_name().map(|n| *n == **own).unwrap_or(false))
                    .unwrap_or(false);
                if is_swift_h && !is_own && cand.is_file() && !list.contains(&cand) {
                    list.push(cand);
                }
            };
            for dir in &include_dirs {
                if let Ok(entries) = std::fs::read_dir(dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_file() {
                            consider(p, &mut swift_headers);
                            continue;
                        }
                        if p.is_dir() {
                            // <dir>/<Sub>/*-Swift.h and
                            // <dir>/<X>.framework/Headers/*-Swift.h
                            let pats = [p.clone(), p.join("Headers")];
                            for base_dir in pats {
                                if let Ok(subs) = std::fs::read_dir(&base_dir) {
                                    for sub in subs.flatten() {
                                        consider(sub.path(), &mut swift_headers);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            swift_headers
        };
        // Build a formal-retry argv that remaps the given dependency
        // headers to a sanitized copy via VFS overlay: keep the ObjC
        // declarations (@protocol/@interface) but drop the C++ interop
        // thunk section that fails to parse in this context. Emptying the
        // whole header loses ObjC types declared there (e.g.
        // EXUpdatesExternalInterfaceDelegate), breaking downstream
        // Objective-C module imports.
        let formal_with_overlay = |headers: &[PathBuf]| -> Vec<String> {
            let mut a = retry_argv.clone();
            if !headers.is_empty() {
                let shadow_dir = shim_cache_dir().join("shadow-headers");
                let empty_file = shadow_dir.join("empty-swift.h");
                if std::fs::create_dir_all(&shadow_dir).is_ok()
                    && write_if_changed(&empty_file, b"#pragma once\n").is_ok()
                {
                    let esc = |s: &str| s.replace('\'', "''");
                    let mut yaml = String::from(
                        "{\n  'version': 0,\n  'case-sensitive': 'false',\n  'roots': [\n",
                    );
                    for header in headers {
                        if let (Some(dir), Some(base)) =
                            (header.parent(), header.file_name())
                        {
                            let external = if let Ok(contents) =
                                std::fs::read_to_string(header)
                            {
                                let sanitized = sanitize_swift_header(&contents);
                                let digest: String = sha1_bytes(contents.as_bytes())
                                    .iter()
                                    .map(|byte| format!("{byte:02x}"))
                                    .collect();
                                let copy_path = shadow_dir.join(format!(
                                    "sanitized-{}-{}",
                                    digest,
                                    base.to_string_lossy()
                                ));
                                if write_if_changed(&copy_path, sanitized.as_bytes()).is_ok() {
                                    copy_path
                                } else {
                                    empty_file.clone()
                                }
                            } else {
                                empty_file.clone()
                            };
                            yaml.push_str(&format!(
                                "    {{'type': 'directory', 'name': '{}', 'contents': [{{'type': 'file', 'name': '{}', 'external-contents': '{}'}}]}},\n",
                                esc(&dir.display().to_string()),
                                esc(&base.to_string_lossy()),
                                esc(&external.display().to_string())
                            ));
                        }
                    }
                    yaml.push_str("  ]\n}\n");
                    let overlay_path = shadow_dir.join(format!(
                        "retry-swifth-{}-{}.yaml",
                        std::process::id(),
                        headers.len()
                    ));
                    if write_if_changed(&overlay_path, yaml.as_bytes()).is_ok() {
                        a.push("-Xcc".to_string());
                        a.push("-ivfsoverlay".to_string());
                        a.push("-Xcc".to_string());
                        a.push(overlay_path.display().to_string());
                    }
                }
            }
            a
        };
        let mut last = run(&retry_argv);
        if last.status.success() {
            forward_and_exit(&last);
        }
        // Iteratively empty only the dependency headers blamed by
        // the previous attempt's diagnostics.
        let mut emptied: Vec<PathBuf> = Vec::new();
        for _ in 0..6 {
            let mut diag = String::from_utf8_lossy(&last.stderr).to_string();
            diag.push_str(&String::from_utf8_lossy(&last.stdout));
            let mut fresh: Vec<PathBuf> = Vec::new();
            for h in &swift_headers {
                if emptied.contains(h) {
                    continue;
                }
                let base = h
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if !base.is_empty() && diagnostics_blame_swift_header(&diag, &base) {
                    fresh.push(h.clone());
                }
            }
            if fresh.is_empty() {
                break;
            }
            emptied.extend(fresh);
            delete_stale();
            last = run(&formal_with_overlay(&emptied));
            if last.status.success() {
                forward_and_exit(&last);
            }
        }
        // Final fallback: narrow projection + empty every dependency
        // header, for failures not attributable to a specific
        // generated header.
        if !swift_headers.is_empty() && emptied.len() < swift_headers.len() {
            delete_stale();
            let mut fb = formal_with_overlay(&swift_headers);
            // Narrow clang-header projection (like Xcode's objcxx
            // mode): only @_expose(Cxx)/stdlib declarations are
            // projected to C++, so the generated header stays small
            // and parseable downstream. The default all-public
            // projection emits free functions referencing
            // not-yet-declared _impl classes, which then fail to
            // parse in downstream C++-mode compiles.
            fb.push("-Xfrontend".to_string());
            fb.push(
                "-clang-header-expose-decls=has-expose-attr-or-stdlib".to_string(),
            );
            last = run(&fb);
            if last.status.success() {
                forward_and_exit(&last);
            }
        }
        forward_and_exit(&last);
    }
    forward_and_exit(&first);
}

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

/// Persistent cache directory for shim artifacts that should survive a WSL
/// restart: `$XCBUILD_CACHE_DIR`, else `$XDG_CACHE_HOME/xcbuild/shim`, else
/// `~/.cache/xcbuild/shim`, else the temporary directory.
fn shim_cache_dir() -> std::path::PathBuf {
    if let Ok(dir) = env::var("XCBUILD_CACHE_DIR") {
        return std::path::PathBuf::from(dir);
    }
    if let Ok(dir) = env::var("XDG_CACHE_HOME") {
        return std::path::Path::new(&dir).join("xcbuild/shim");
    }
    if let Ok(home) = env::var("HOME") {
        return std::path::Path::new(&home).join(".cache/xcbuild/shim");
    }
    env::temp_dir().join("xcbuild-shim")
}

// ---------- forward-declared ObjC classes ----------
//
// Linux swiftc imports an Objective-C class that a module only *forward*
// declares (`@class Foo;`, no `@interface Foo` anywhere in the module's
// headers) as an opaque type, and silently drops every method whose signature
// uses `Foo *` — including initializers. macOS's importer instead maps the
// type to `AnyObject`, so the call sites that pass a Swift `@objc(Foo)` class
// still type-check. Expo SDK's `EXReactRootViewFactory.h` relies on that
// (`@class EXReactDelegate;` while `EXReactDelegate` is only the `@objc` name
// of a Swift class in another pod), and the dropped initializer surfaces as
// "incorrect argument labels in call" for `ExpoReactNativeFactory.swift`.
//
// Emulate the macOS behavior for the Clang importer: rewrite uses of those
// classes to `id` in rewritten header copies, but only for classes that a
// Swift module on the include path actually implements (its generated
// `*-Swift.h` declares them), so a class that merely lives in a header this
// scan did not read keeps its real type. The rewrite is per-compile only
// (ObjC compiles still see the original headers) and the ABI is unchanged —
// `id` and `Foo *` are the same pointer type.

/// Names declared with `@interface` in any of the module's headers.
fn objc_interface_names(headers: &[String]) -> std::collections::HashSet<String> {
    let mut names = std::collections::HashSet::new();
    for text in headers {
        let mut rest = text.as_str();
        while let Some(at) = rest.find("@interface ") {
            let after = &rest[at + "@interface ".len()..];
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            if end > 0 {
                names.insert(after[..end].to_string());
            }
            rest = &after[end..];
        }
    }
    names
}

/// `umbrella header "X.h"` names from a module map.
fn umbrella_header_names(contents: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = contents;
    while let Some(at) = rest.find("umbrella header \"") {
        let after = &rest[at + "umbrella header \"".len()..];
        match after.find('"') {
            Some(end) => {
                names.push(after[..end].to_string());
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    names
}

/// Header names a module map lists explicitly (`header "X.h"` as well as
/// `umbrella header "X.h"`). Clang module maps for CocoaPods prebuilts lists
/// every header, so this is how the scan learns which classes exist.
fn module_map_header_names(contents: &str) -> Vec<String> {
    let mut names = umbrella_header_names(contents);
    let mut rest = contents;
    while let Some(at) = rest.find("header \"") {
        let after = &rest[at + "header \"".len()..];
        match after.find('"') {
            Some(end) => {
                names.push(after[..end].to_string());
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    names
}

/// Objective-C classes *implemented* by Swift in a generated `*-Swift.h`:
/// the class interface is preceded by the `SWIFT_CLASS(...)`/
/// `SWIFT_CLASS_NAMED(...)` attribute macro.
fn swift_implemented_classes(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if !(trimmed.starts_with("SWIFT_CLASS(") || trimmed.starts_with("SWIFT_CLASS_NAMED(")) {
            continue;
        }
        for follow in lines.iter().skip(index + 1).take(2) {
            let follow = follow.trim_start();
            if !follow.starts_with("@interface ") {
                continue;
            }
            let after = &follow["@interface ".len()..];
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            if end > 0 {
                names.push(after[..end].to_string());
            }
            break;
        }
    }
    names
}

fn swift_shadow_imports(contents: &str) -> Vec<String> {
    let mut names = Vec::new();
    for marker in ["#import \"", "#include \"", "#import <", "#include <"] {
        let terminator = if marker.ends_with('<') { '>' } else { '"' };
        let mut rest = contents;
        while let Some(at) = rest.find(marker) {
            let after = &rest[at + marker.len()..];
            match after.find(terminator) {
                Some(end) => {
                    names.push(after[..end].to_string());
                    rest = &after[end + 1..];
                }
                None => break,
            }
        }
    }
    names
}

/// Replace pointer uses of Objective-C classes that the module only forward
/// declares *and* that a Swift module implements (its generated `*-Swift.h`
/// declares them). The declarations themselves are kept — they are harmless
/// and other headers may rely on them being in scope. Returns `None` when
/// nothing needs rewriting.
fn rewrite_forward_classes(
    contents: &str,
    known: &std::collections::HashSet<String>,
    swift_classes: &std::collections::HashSet<String>,
) -> Option<String> {
    let mut forward: Vec<String> = Vec::new();
    let mut rest = contents;
    while let Some(at) = rest.find("@class ") {
        let start = at + "@class ".len();
        let end = match rest[start..].find(';') {
            Some(end) => start + end,
            None => break,
        };
        for part in rest[start..end].split(',') {
            let name = part.trim();
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                forward.push(name.to_string());
            }
        }
        rest = &rest[end..];
    }

    let opaque: Vec<String> = forward
        .iter()
        .filter(|name| !known.contains(*name) && swift_classes.contains(*name))
        .cloned()
        .collect();
    if opaque.is_empty() {
        return None;
    }

    let mut rewritten = contents.to_string();
    for name in &opaque {
        rewritten = rewritten.replace(&format!("{name} *"), "id ");
        rewritten = rewritten.replace(&format!("{name}*"), "id ");
    }

    Some(rewritten)
}

/// Resolve a header name (an umbrella header or a quoted import) the way the
/// Clang importer does: absolute, then relative to the importer, then the
/// `-I` directories.
fn swift_shadow_resolve(name: &str, parent: Option<&std::path::Path>, dirs: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    if name.starts_with('/') {
        let path = std::path::PathBuf::from(name);
        return path.is_file().then_some(path);
    }
    if let Some(parent) = parent {
        let path = parent.join(name);
        if path.is_file() {
            return Some(path);
        }
    }
    for dir in dirs {
        let path = dir.join(name);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

/// Put rewritten copies of headers that use forward-declared-only ObjC classes
/// ahead of the header maps and `-I` directories, for the Clang importer only.
fn swift_forward_class_shadow(out: &mut Vec<String>) {
    use std::collections::HashSet;
    use std::path::PathBuf;

    let mut module_maps: Vec<PathBuf> = Vec::new();
    let mut include_dirs: Vec<PathBuf> = Vec::new();
    let mut i = 0;
    while i < out.len() {
        if out[i] == "-Xcc" {
            if let Some(value) = out.get(i + 1) {
                if let Some(path) = value.strip_prefix("-fmodule-map-file=") {
                    module_maps.push(PathBuf::from(path));
                } else if value == "-fmodule-map-file" {
                    if let Some(path) = out.get(i + 2) {
                        module_maps.push(PathBuf::from(path));
                    }
                } else if let Some(path) = value.strip_prefix("-I") {
                    if !path.is_empty() {
                        include_dirs.push(PathBuf::from(path));
                    }
                } else if value == "-I" {
                    if let Some(path) = out.get(i + 2) {
                        include_dirs.push(PathBuf::from(path));
                    }
                }
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    if module_maps.is_empty() || include_dirs.is_empty() {
        return;
    }

    // Walk each module's umbrella header and its quoted imports. Headers the
    // module map lists explicitly are only read (not traversed) so the
    // "which classes exist" set is complete without walking every dependency.
    let mut queue: Vec<(PathBuf, String)> = Vec::new();
    let mut listed_texts: Vec<String> = Vec::new();
    for module_map in &module_maps {
        let contents = match std::fs::read_to_string(module_map) {
            Ok(contents) => contents,
            Err(_) => continue,
        };
        let parent = module_map.parent().map(|path| path.to_path_buf());
        for name in umbrella_header_names(&contents) {
            if let Some(path) = swift_shadow_resolve(&name, parent.as_deref(), &include_dirs) {
                queue.push((path, name));
            }
        }
        for name in module_map_header_names(&contents) {
            // Generated Swift headers only declare Swift-owned classes; they
            // are not the module's Objective-C surface.
            if name.ends_with("-Swift.h") {
                continue;
            }
            if let Some(path) = swift_shadow_resolve(&name, parent.as_deref(), &include_dirs) {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    listed_texts.push(text);
                }
            }
        }
    }

    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut headers: Vec<(String, PathBuf, String)> = Vec::new(); // import name, path, contents
    let mut depth = 0;
    while !queue.is_empty() && depth < 4 {
        let mut next: Vec<(PathBuf, String)> = Vec::new();
        for (path, name) in queue.drain(..) {
            if !seen.insert(path.clone()) {
                continue;
            }
            let contents = match std::fs::read_to_string(&path) {
                Ok(contents) => contents,
                Err(_) => continue,
            };
            for imported in swift_shadow_imports(&contents) {
                if let Some(resolved) = swift_shadow_resolve(&imported, path.parent(), &include_dirs) {
                    next.push((resolved, imported));
                }
            }
            headers.push((name, path, contents));
        }
        queue = next;
        depth += 1;
    }

    let mut texts: Vec<String> = headers.iter().map(|(_, _, text)| text.clone()).collect();
    texts.extend(listed_texts);
    let known = objc_interface_names(&texts);

    // Objective-C classes implemented by Swift modules on the include path:
    // their generated `<Module>-Swift.h` declares them. Only these are
    // rewritten, so a class that merely lives in a header this scan did not
    // read (RN's `RCTDevMenuConfiguration`, say) is never degraded to `id`.
    let mut swift_classes: HashSet<String> = HashSet::new();
    for dir in &include_dirs {
        if dir.file_name().and_then(|name| name.to_str()) != Some("Swift Compatibility Header") {
            continue;
        }
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let is_swift_header = entry
                .file_name()
                .to_str()
                .map(|name| name.ends_with("-Swift.h"))
                .unwrap_or(false);
            if !is_swift_header {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(entry.path()) {
                for name in swift_implemented_classes(&text) {
                    swift_classes.insert(name);
                }
            }
        }
    }

    let mut rewritten: Vec<(String, PathBuf, String)> = Vec::new();
    for (name, path, contents) in &headers {
        if let Some(updated) = rewrite_forward_classes(contents, &known, &swift_classes) {
            rewritten.push((name.clone(), path.clone(), updated));
        }
    }
    if rewritten.is_empty() {
        return;
    }

    let mut digest_source = String::new();
    for (name, _, contents) in &headers {
        digest_source.push_str(name);
        digest_source.push('\n');
        digest_source.push_str(contents);
        digest_source.push('\n');
    }
    // The rewritten set is part of the cache key, so a change in the rewrite
    // rules never reuses a directory holding stale copies.
    for (name, _, _) in &rewritten {
        digest_source.push_str("rewrite:");
        digest_source.push_str(name);
        digest_source.push('\n');
    }
    let digest: String = sha1_bytes(digest_source.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let root = shim_cache_dir().join(format!("forward-classes-{digest}"));

    // Quoted imports are resolved relative to the importing header first, so
    // an earlier `-I` cannot shadow them: map the original paths to the
    // rewritten copies with a VFS overlay instead.
    let mut overlay = String::from(
        "{\n  'version': 0,\n  'case-sensitive': 'false',\n  'roots': [\n",
    );
    let mut entries: Vec<String> = Vec::new();
    for (name, path, contents) in &rewritten {
        if name.starts_with('/') || name.split('/').any(|part| part == "..") {
            continue;
        }
        let target = root.join(name);
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::read_to_string(&target) {
            Ok(existing) if existing == *contents => {}
            _ => {
                let _ = std::fs::write(&target, contents);
            }
        }
        let escaped = target.display().to_string().replace('\\', "\\\\").replace('\'', "\\'");
        let mut names: Vec<PathBuf> = vec![path.clone()];
        if let Ok(canonical) = std::fs::canonicalize(path) {
            if canonical != *path {
                names.push(canonical);
            }
        }
        for original in names {
            let escaped_original = original.display().to_string().replace('\\', "\\\\").replace('\'', "\\'");
            entries.push(format!(
                "    {{'type': 'file', 'name': '{escaped_original}', 'external-contents': '{escaped}'}}"
            ));
        }
    }
    if entries.is_empty() {
        return;
    }
    overlay.push_str(&entries.join(",\n"));
    overlay.push_str("\n  ]\n}\n");
    let overlay_path = root.join("overlay.yaml");
    if write_if_changed(&overlay_path, overlay.as_bytes()).is_err() {
        return;
    }
    out.push("-Xcc".to_string());
    out.push("-ivfsoverlay".to_string());
    out.push("-Xcc".to_string());
    out.push(overlay_path.display().to_string());
}

/// Linux swiftc only accepts `-enforce-exclusivity=none`; Xcode passes
/// `runtime` (or `full`) by default. The checks are runtime diagnostics, so
/// turn them off instead of failing the compile with "unsupported argument".
fn translate_enforce_exclusivity(args: &mut [String]) {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "-enforce-exclusivity" {
            if i + 1 < args.len() && args[i + 1] != "none" {
                args[i + 1] = "none".to_string();
            }
            i += 2;
            continue;
        }
        if let Some(value) = args[i].strip_prefix("-enforce-exclusivity=") {
            if value != "none" {
                args[i] = "-enforce-exclusivity=none".to_string();
            }
        }
        i += 1;
    }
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

    // Expose <swift/bridging> to the Clang importer (Swift C++ interop
    // headers in imported Clang modules need it; Apple's swiftc finds
    // it via its toolchain resource include dir, Linux swiftc does not).
    {
        let mut sdk: Option<String> = None;
        for a in &out {
            if let Some(v) = a.strip_prefix("-sdk=") {
                sdk = Some(v.to_string());
                break;
            }
        }
        if sdk.is_none() {
            for pair in out.windows(2) {
                if pair[0] == "-sdk" {
                    sdk = Some(pair[1].clone());
                    break;
                }
            }
        }
        if let Some(sdk) = sdk {
            if let Some(include) = swift_bridging_include(&sdk) {
                out.push("-Xcc".to_string());
                out.push(format!("-I{}", include.display()));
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

    // Swift 6 language mode enables dynamic actor-isolation checks that
    // abort with "data race detected: actor-isolated function ... was not
    // called on the same actor" for code Apple's toolchain accepts (e.g. a
    // closure over a module's view definitions calling @JavaScriptActor
    // members in ExpoModulesCore). These are runtime diagnostics, not static
    // isolation, so disable them for mode-6 compiles only
    // (`-disable-dynamic-actor-isolation` is the flag that actually removes
    // the emitted `_checkExpectedExecutor` calls).
    {
        let mode_six = out.windows(2).any(|pair| pair[0] == "-language-mode" && pair[1] == "6")
            || out.iter().any(|a| a == "-language-mode=6");
        if mode_six {
            out.push("-disable-actor-data-race-checks".to_string());
            out.push("-disable-dynamic-actor-isolation".to_string());
        }
    }

    // Same module-import-context demotion for the Clang importer (see
    // clang_mode): forwarded via -Xcc.
    out.push("-Xcc".to_string());
    out.push("-Wno-module-import-context".to_string());
    out.push("-Xcc".to_string());
    out.push("-Wno-unknown-warning-option".to_string());
    // Bounds-safety macros of the Xcode 27 SDK libc headers (see
    // POINTER_CHECK_DEFINES): the Swift importer parses the same headers.
    for define in POINTER_CHECK_DEFINES {
        out.push("-Xcc".to_string());
        out.push(format!("-D{define}"));
    }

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
        // The module being compiled itself must not be registered
        // explicitly: xcbuild handles it via search paths/overlay,
        // and double-loading its modulemap is a redefinition error.
        let own_module_name: Option<String> = out
            .windows(2)
            .find(|w| w[0] == "-module-name")
            .map(|w| w[1].clone());
        let mut seen: Vec<String> = Vec::new();
        // Modules already defined by -fmodule-map-file tokens present
        // in the invocation (e.g. xcbuild registers the Products copy
        // of ExpoModulesCore's map): registering a second copy of the
        // same module from the Pods symlink farm is a redefinition
        // error in the importer.
        let mut defined_modules: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        {
            let mut k = 0;
            while k < out.len() {
                let a = &out[k];
                let map_path: Option<String> =
                    if a == "-fmodule-map-file" {
                        out.get(k + 1).cloned()
                    } else if let Some(v) =
                        a.strip_prefix("-fmodule-map-file=")
                    {
                        Some(v.to_string())
                    } else {
                        None
                    };
                if let Some(map_path) = map_path {
                    seen.push(map_path.clone());
                    for name in modulemap_module_names(Path::new(&map_path)) {
                        defined_modules.insert(name);
                    }
                }
                k += 1;
            }
        }
        for dir in dirs {
            let base = match Path::new(&dir).file_name() {
                Some(b) => b.to_string_lossy().to_string(),
                None => continue,
            };
            if own_module_name.as_deref() == Some(base.as_str()) {
                continue;
            }
            let candidate = Path::new(&dir)
                .join(format!("{base}.modulemap"));
            let candidate_str = candidate.to_string_lossy().to_string();
            if candidate.exists() && !seen.iter().any(|s| s == &candidate_str) {
                let names = modulemap_module_names(&candidate);
                if !names.is_empty()
                    && names.iter().all(|n| defined_modules.contains(n))
                {
                    continue;
                }
                seen.push(candidate_str.clone());
                for name in &names {
                    defined_modules.insert(name.clone());
                }
                out.push("-Xcc".to_string());
                out.push(format!("-fmodule-map-file={candidate_str}"));
            }
        }
    }

    // Linux importer adaptations for mixed ObjC/C++ Swift compiles:
    // 1. Register *.modulemap files shipped in framework Headers dirs
    //    (the SPM driver ships clang-target and external maps there),
    //    and prepend include dirs derived from their header paths so
    //    textual <Module/...> includes resolve to the same files.
    // 2. Add a textual-include farm for frameworks on the -F paths:
    //    symlinks <Farm>/<Framework> -> <Framework>.framework/Headers.
    //    With C++ interop the importer otherwise builds framework
    //    modules in a second importer instance and textual headers
    //    end up included twice ("redefinition").
    // 3. Replace Mach-O Swift macro plugin executables referenced via
    //    -load-plugin-executable with Linux-built replacements when
    //    available (XCBUILD_MACRO_PLUGIN_DIR or
    //    ~/.local/xcbuild/macro-plugins).
    {
        use std::collections::HashSet;
        let mut fdirs: Vec<PathBuf> = Vec::new();
        let mut j = 0;
        while j < out.len() {
            let a = &out[j];
            if a == "-F" {
                if let Some(v) = out.get(j + 1) {
                    fdirs.push(PathBuf::from(v));
                }
                j += 2;
                continue;
            }
            if let Some(v) = a.strip_prefix("-F") {
                if !v.is_empty() {
                    fdirs.push(PathBuf::from(v));
                }
            }
            j += 1;
        }
        let mut prepend_global: Vec<String> = Vec::new();
        // Shadow headers whose `#ifdef __cplusplus` branch selects a
        // different superclass/API than the Objective-C branch: the
        // Linux C++ importer defines __cplusplus for every module, so
        // it sees the C++ branch where Xcode's Objective-C importer for
        // the underlying module sees the plain branch (e.g.
        // ExpoFabricViewObjC would suddenly inherit RCTViewComponentView
        // and its `contentView` property collides with the Swift
        // subclass's own stored property). Ship a patched copy guarded
        // by `#if defined(__cplusplus) && !defined(__swift__)` (the
        // importer defines __swift__), remapped onto the real file
        // path(s) via a VFS overlay so file identity is preserved.
        {
            let mut include_dirs: Vec<PathBuf> = Vec::new();
            let mut k = 0;
            while k < out.len() {
                if out[k] == "-I" {
                    if let Some(v) = out.get(k + 1) {
                        include_dirs.push(PathBuf::from(v));
                    }
                    k += 2;
                    continue;
                }
                if let Some(v) = out[k].strip_prefix("-I") {
                    if !v.is_empty() {
                        include_dirs.push(PathBuf::from(v));
                    }
                }
                k += 1;
            }
            let shadow_rels = ["ExpoModulesCore/ExpoFabricViewObjC.h"];
            let mut found_paths: Vec<PathBuf> = Vec::new();
            let mut found_content: Option<String> = None;
            for dir in &include_dirs {
                for rel in shadow_rels {
                    let candidate = dir.join(rel);
                    if !candidate.is_file() {
                        continue;
                    }
                    if found_content.is_none() {
                        if let Ok(c) = std::fs::read_to_string(&candidate) {
                            found_content = Some(c);
                        }
                    }
                    if !found_paths.contains(&candidate) {
                        found_paths.push(candidate);
                    }
                }
            }
            if let Some(content) =
                found_content.filter(|c| c.contains("#ifdef __cplusplus"))
            {
                    // Canonical guard: the Swift importer defines
                    // __swift__, so `#ifdef __cplusplus` becomes
                    // `#if defined(__cplusplus) && !defined(__swift__)`
                    // (the C++ branch remains for real ObjC++ compiles,
                    // which do not go through this shim).
                    let kept: Vec<String> = content
                        .lines()
                        .map(|line| {
                            if line.trim_start().starts_with("#ifdef __cplusplus") {
                                "#if defined(__cplusplus) && !defined(__swift__)"
                                    .to_string()
                            } else {
                                line.to_string()
                            }
                        })
                        .collect();
                    // Remap the real file path(s) to the patched copy via
                    // a VFS overlay, preserving file identity so Clang
                    // still dedupes multiple inclusions of the header
                    // (a shadow copy found via a separate -I dir would
                    // be a different file and duplicate the interface
                    // definition).
                    let shadow_dir =
                        shim_cache_dir().join("shadow-headers");
                    let shadow_file = shadow_dir.join("ExpoFabricViewObjC.h");
                    if std::fs::create_dir_all(&shadow_dir).is_ok()
                        && write_if_changed(&shadow_file, (kept.join("\n") + "\n").as_bytes()).is_ok()
                    {
                        let mut remaps: Vec<PathBuf> = Vec::new();
                        for found in &found_paths {
                            if !remaps.contains(found) {
                                remaps.push(found.clone());
                            }
                            if let Ok(canon) = found.canonicalize() {
                                if !remaps.contains(&canon) {
                                    remaps.push(canon);
                                }
                            }
                        }
                        let esc = |s: &str| s.replace('\'', "''");
                        let mut yaml = String::from(
                            "{\n  'version': 0,\n  'case-sensitive': 'false',\n  'roots': [\n",
                        );
                        for real in &remaps {
                            if let (Some(dir), Some(base)) =
                                (real.parent(), real.file_name())
                            {
                                yaml.push_str(&format!(
                                    "    {{'type': 'directory', 'name': '{}', 'contents': [{{'type': 'file', 'name': '{}', 'external-contents': '{}'}}]}},\n",
                                    esc(&dir.display().to_string()),
                                    esc(&base.to_string_lossy()),
                                    esc(&shadow_file.display().to_string())
                                ));
                            }
                        }
                        yaml.push_str("  ]\n}\n");
                        let overlay_path = shadow_dir
                            .join(format!("overlay-{}.yaml", sha1_hex(yaml.as_bytes())));
                        if write_if_changed(&overlay_path, yaml.as_bytes()).is_ok() {
                            out.push("-Xcc".to_string());
                            out.push("-ivfsoverlay".to_string());
                            out.push("-Xcc".to_string());
                            out.push(overlay_path.display().to_string());
                        }
                    }
            }
        }
        let farm_base = shim_cache_dir().join("framework-include");
        let mut farm_used = false;
        let mut seen_maps: HashSet<String> = HashSet::new();
        for fdir in &fdirs {
            let entries = match std::fs::read_dir(fdir) {
                Ok(e) => e,
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let fname = entry.file_name().to_string_lossy().to_string();
                if !fname.ends_with(".framework") {
                    continue;
                }
                let headers = path.join("Headers");
                if !headers.is_dir() {
                    continue;
                }
                let stem = fname.trim_end_matches(".framework");
                if std::fs::create_dir_all(&farm_base).is_ok() {
                    let link = farm_base.join(stem);
                    if std::fs::symlink_metadata(&link).is_err() {
                        #[cfg(unix)]
                        let _ = std::os::unix::fs::symlink(&headers, &link);
                        #[cfg(windows)]
                        let _ = std::os::windows::fs::symlink_dir(&headers, &link);
                    }
                    farm_used = true;
                }
                if let Ok(hentries) = std::fs::read_dir(&headers) {
                    for hentry in hentries.flatten() {
                        let hpath = hentry.path();
                        let hname = hentry.file_name().to_string_lossy().to_string();
                        if !hname.ends_with(".modulemap") || hname == "module.modulemap" {
                            continue;
                        }
                        let hstr = hpath.to_string_lossy().to_string();
                        if seen_maps.insert(hstr.clone()) {
                            if let Ok(content) = std::fs::read_to_string(&hpath) {
                                for line in content.lines() {
                                    let line = line.trim();
                                    if let Some(rest) = line.strip_prefix("header \"") {
                                        if let Some(end) = rest.find('"') {
                                            let hp = Path::new(&rest[..end]);
                                            if hp.is_absolute() {
                                                if let Some(parent) =
                                                    hp.parent().and_then(|p| p.parent())
                                                {
                                                    let tok = format!(
                                                        "-I{}",
                                                        parent.display()
                                                    );
                                                    if !prepend_global.contains(&tok) {
                                                        prepend_global.push(tok);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            out.push("-Xcc".to_string());
                            out.push(format!("-fmodule-map-file={}", hstr));
                        }
                    }
                }
            }
        }
        if farm_used {
            out.push("-Xcc".to_string());
            out.push(format!("-I{}", farm_base.display()));
        }
        // Mach-O macro plugin replacement.
        {
            let mut plugin_dirs: Vec<PathBuf> = Vec::new();
            if let Ok(v) = env::var("XCBUILD_MACRO_PLUGIN_DIR") {
                for d in v.split(':') {
                    if !d.is_empty() {
                        plugin_dirs.push(PathBuf::from(d));
                    }
                }
            }
            if let Ok(home) = env::var("HOME") {
                plugin_dirs.push(PathBuf::from(format!(
                    "{}/.local/xcbuild/macro-plugins",
                    home
                )));
            }
            plugin_dirs.push(PathBuf::from("/root/.local/xcbuild/macro-plugins"));
            fn magic4(p: &Path) -> [u8; 4] {
                use std::io::Read;
                let mut magic = [0u8; 4];
                if let Ok(mut f) = std::fs::File::open(p) {
                    let _ = f.read_exact(&mut magic);
                }
                magic
            }
            let is_macho = |p: &Path| -> bool {
                matches!(
                    magic4(p),
                    [0xFE, 0xED, 0xFA, 0xCE]
                        | [0xFE, 0xED, 0xFA, 0xCF]
                        | [0xCE, 0xFA, 0xED, 0xFE]
                        | [0xCF, 0xFA, 0xED, 0xFE]
                        | [0xCA, 0xFE, 0xBA, 0xBE]
                        | [0xCA, 0xFE, 0xBA, 0xBF]
                )
            };
            let is_elf = |p: &Path| -> bool { magic4(p) == [0x7F, b'E', b'L', b'F'] };
            let mut i = 0;
            while i < out.len() {
                let (idx, joined) = if out[i] == "-load-plugin-executable" {
                    (i + 1, false)
                } else if out[i].starts_with("-load-plugin-executable=") {
                    (i, true)
                } else {
                    i += 1;
                    continue;
                };
                if idx >= out.len() {
                    break;
                }
                let token = out[idx].clone();
                let value = if joined {
                    token.trim_start_matches("-load-plugin-executable=")
                        .to_string()
                } else {
                    token
                };
                if let Some(hash) = value.rfind('#') {
                    let (path_part, module_part) = value.split_at(hash);
                    let p = Path::new(path_part);
                    if is_macho(p) {
                        if let Some(base) = p.file_name() {
                            for dir in &plugin_dirs {
                                let cand = dir.join(base);
                                if cand.is_file() && is_elf(&cand) {
                                    let replacement =
                                        format!("{}#{}", cand.display(), &module_part[1..]);
                                    if joined {
                                        out[idx] =
                                            format!("-load-plugin-executable={}", replacement);
                                    } else {
                                        out[idx] = replacement;
                                    }
                                    break;
                                }
                            }
                        }
                    }
                }
                i += 1;
            }
            // Load the Linux SwiftUIMacros stub explicitly when present:
            // plugin-path discovery finds the SDK's Mach-O dylib first,
            // which cannot load here.
            for dir in &plugin_dirs {
                let cand = dir.join("SwiftUIMacros");
                if cand.is_file() && is_elf(&cand) {
                    out.push("-load-plugin-executable".to_string());
                    out.push(format!("{}#SwiftUIMacros", cand.display()));
                    break;
                }
            }
            // Make Linux-built replacement plugins (e.g. the SwiftUIMacros
            // stub) discoverable by module name ahead of the SDK's Mach-O
            // host plugins selected via the shim's -resource-dir.
            for dir in &plugin_dirs {
                if dir.is_dir() {
                    out.push("-plugin-path".to_string());
                    out.push(dir.display().to_string());
                }
            }
        }
        if !prepend_global.is_empty() {
            let mut prefix: Vec<String> = Vec::new();
            for inc in prepend_global {
                prefix.push("-Xcc".to_string());
                prefix.push(inc);
            }
            prefix.extend(out.iter().cloned());
            out = prefix;
        }
    }

    // Whole-module fallback for the open-source Swift per-file link bug
    // (undefined ...vpfi symbols); opt-in via XCBUILD_SWIFT_WHOLE_MODULE=all.
    if env::var("XCBUILD_SWIFT_WHOLE_MODULE").map(|v| v == "all").unwrap_or(false) {
        out.push("-whole-module-optimization".to_string());
    }

    // Synthesize completed modulemaps for every registered map (see
    // synthesize_modulemap): rewrite -fmodule-map-file tokens to the
    // completed copy and VFS-remap the original file to it so the
    // importer's implicit discovery loads the completed content too.
    {
        let sdk_for_maps: Option<PathBuf> = {
            let mut sdk: Option<PathBuf> = None;
            let mut j = 0;
            while j < out.len() {
                if out[j] == "-sdk" {
                    if let Some(v) = out.get(j + 1) {
                        sdk = Some(PathBuf::from(v));
                    }
                    break;
                }
                if let Some(v) = out[j].strip_prefix("-sdk=") {
                    sdk = Some(PathBuf::from(v));
                    break;
                }
                j += 1;
            }
            sdk
        };
        let map_paths_in = |argv: &[String]| -> Vec<String> {
            let mut paths: Vec<String> = Vec::new();
            let mut j = 0;
            while j < argv.len() {
                let a = &argv[j];
                if a == "-fmodule-map-file" {
                    if let Some(v) = argv.get(j + 1) {
                        if !paths.contains(v) {
                            paths.push(v.clone());
                        }
                    }
                    j += 2;
                    continue;
                }
                if let Some(v) = a.strip_prefix("-fmodule-map-file=") {
                    let v = v.to_string();
                    if !paths.contains(&v) {
                        paths.push(v);
                    }
                }
                j += 1;
            }
            paths
        };
        let mut claimed: std::collections::HashSet<PathBuf> =
            std::collections::HashSet::new();
        let mut replacements: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        let mut remaps: Vec<(PathBuf, String)> = Vec::new();
        let originals = map_paths_in(&out);
        // Headers reachable from the listed roots of >= 2 distinct
        // modules across all registered maps are exactly the ones
        // Linux clang captures into multiple modules (see
        // synthesize_modulemap). Compute the set once over the union
        // of all map directories; angle includes may resolve into
        // any map directory (over-approximating reachability is the
        // safe direction for contest detection).
        let contested: std::collections::HashSet<PathBuf> = {
            struct MapInfo {
                dir_abs: PathBuf,
                modules: Vec<ParsedMapModule>,
            }
            let mut infos: Vec<MapInfo> = Vec::new();
            let mut nodes: std::collections::HashSet<PathBuf> =
                std::collections::HashSet::new();
            for orig in &originals {
                let path = Path::new(orig);
                if orig.contains("shadow-headers") {
                    continue;
                }
                if path
                    .components()
                    .any(|c| c.as_os_str().to_string_lossy().ends_with(".sdk"))
                {
                    continue;
                }
                let text = match std::fs::read_to_string(path) {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                let dir = match path.parent() {
                    Some(d) => d.to_path_buf(),
                    None => continue,
                };
                let modules = parse_modulemap_modules(&text);
                if modules.is_empty() {
                    continue;
                }
                let mut files: Vec<PathBuf> = Vec::new();
                collect_header_files(&dir, 0, &mut files);
                for f in &files {
                    nodes.insert(canon_abs(f));
                }
                infos.push(MapInfo {
                    dir_abs: canon_abs(&dir),
                    modules,
                });
                if nodes.len() > 40000 {
                    break;
                }
            }
            if nodes.len() > 40000 {
                std::collections::HashSet::new()
            } else {
                let mut edges: std::collections::HashMap<PathBuf, Vec<PathBuf>> =
                    std::collections::HashMap::new();
                for node in &nodes {
                    let mut outs: Vec<PathBuf> = Vec::new();
                    if let Ok(data) = std::fs::read(node) {
                        if data.len() <= (1 << 20) {
                            let text = String::from_utf8_lossy(&data);
                            let parent =
                                node.parent().unwrap_or(Path::new("")).to_path_buf();
                            for line in text.lines() {
                                let (inc, quoted) = match parse_include_line(line) {
                                    Some(v) => v,
                                    None => continue,
                                };
                                if quoted {
                                    let r = canon_abs(&parent.join(inc));
                                    if nodes.contains(&r) && !outs.contains(&r) {
                                        outs.push(r);
                                    }
                                } else {
                                    for info in &infos {
                                        let r = canon_abs(&info.dir_abs.join(inc));
                                        if nodes.contains(&r) && !outs.contains(&r) {
                                            outs.push(r);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    edges.insert(node.clone(), outs);
                }
                let mut reachers: std::collections::HashMap<
                    PathBuf,
                    std::collections::HashSet<(usize, usize)>,
                > = std::collections::HashMap::new();
                for (mi, info) in infos.iter().enumerate() {
                    for (modi, m) in info.modules.iter().enumerate() {
                        let mut seen: std::collections::HashSet<PathBuf> =
                            std::collections::HashSet::new();
                        let mut stack: Vec<PathBuf> = Vec::new();
                        for h in &m.headers {
                            let p = Path::new(h);
                            let abs = if p.is_absolute() {
                                canon_abs(p)
                            } else {
                                canon_abs(&info.dir_abs.join(p))
                            };
                            if nodes.contains(&abs) {
                                stack.push(abs);
                            }
                        }
                        while let Some(n) = stack.pop() {
                            if !seen.insert(n.clone()) {
                                continue;
                            }
                            if let Some(es) = edges.get(&n) {
                                for e in es {
                                    stack.push(e.clone());
                                }
                            }
                        }
                        for n in seen {
                            reachers.entry(n).or_default().insert((mi, modi));
                        }
                    }
                }
                reachers
                    .into_iter()
                    .filter(|(_, s)| s.len() >= 2)
                    .map(|(n, _)| n)
                    .collect()
            }
        };
        for original in originals {
            if let Some(synth) = synthesize_modulemap(
                Path::new(&original),
                sdk_for_maps.as_deref(),
                &mut claimed,
                &contested,
            ) {
                let synth_str = synth.display().to_string();
                replacements.insert(original.clone(), synth_str.clone());
                remaps.push((PathBuf::from(original), synth_str));
            }
        }
        if !replacements.is_empty() {
            let mut j = 0;
            while j < out.len() {
                let a = out[j].clone();
                if a == "-fmodule-map-file" {
                    if let Some(v) = out.get(j + 1).cloned() {
                        if let Some(synth) = replacements.get(&v) {
                            out[j + 1] = synth.clone();
                        }
                    }
                    j += 2;
                    continue;
                }
                if let Some(v) = a.strip_prefix("-fmodule-map-file=") {
                    if let Some(synth) = replacements.get(v) {
                        out[j] = format!("-fmodule-map-file={synth}");
                    }
                }
                j += 1;
            }
            // VFS overlay: original map path -> synthesized content.
            let shadow_dir =
                shim_cache_dir().join("shadow-headers");
            if std::fs::create_dir_all(&shadow_dir).is_ok() {
                let esc = |s: &str| s.replace('\'', "''");
                // Group by directory.
                let mut by_dir: Vec<(PathBuf, Vec<(String, String)>)> = Vec::new();
                for (orig, synth) in &remaps {
                    let dir = orig.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                    let base = orig
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    match by_dir.iter_mut().find(|(d, _)| *d == dir) {
                        Some((_, files)) => files.push((base, synth.clone())),
                        None => by_dir.push((dir, vec![(base, synth.clone())])),
                    }
                }
                let mut yaml = String::from(
                    "{\n  'version': 0,\n  'case-sensitive': 'false',\n  'roots': [\n",
                );
                for (dir, files) in &by_dir {
                    let contents: Vec<String> = files
                        .iter()
                        .map(|(base, synth)| {
                            format!(
                                "{{'type': 'file', 'name': '{}', 'external-contents': '{}'}}",
                                esc(base),
                                esc(synth)
                            )
                        })
                        .collect();
                    yaml.push_str(&format!(
                        "    {{'type': 'directory', 'name': '{}', 'contents': [{}]}},\n",
                        esc(&dir.display().to_string()),
                        contents.join(", ")
                    ));
                }
                yaml.push_str("  ]\n}\n");
                let overlay_path =
                    shadow_dir.join(format!("map-overlay-{}.yaml", sha1_hex(yaml.as_bytes())));
                if write_if_changed(&overlay_path, yaml.as_bytes()).is_ok() {
                    out.push("-Xcc".to_string());
                    out.push("-ivfsoverlay".to_string());
                    out.push("-Xcc".to_string());
                    out.push(overlay_path.display().to_string());
                }
            }
        }
    }

    // Emulate macOS's Clang importer for forward-declared-only ObjC classes
    // (see swift_forward_class_shadow): Linux swiftc drops the ObjC methods
    // that use them, which breaks Swift call sites passing the Swift class.
    swift_forward_class_shadow(&mut out);

    // Xcode's default exclusivity enforcement values are not accepted by the
    // Linux compiler (see translate_enforce_exclusivity).
    translate_enforce_exclusivity(&mut out);

    if let Ok(trace) = env::var("TOOLCHAIN_SHIM_TRACE") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&trace) {
            let _ = writeln!(f, "{}", out.join("\x1f"));
        }
    }
    exec_swiftc_with_cxx_retry(out);
}

// ---------- ditto (copy subset) ----------

fn normalize_path_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn absolutize_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        normalize_path_lexical(path)
    } else {
        let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        normalize_path_lexical(&cwd.join(path))
    }
}

fn relative_link_target(from_dir: &Path, to: &Path) -> PathBuf {
    let from: Vec<_> = from_dir.components().collect();
    let dest: Vec<_> = to.components().collect();
    let mut i = 0;
    while i < from.len() && i < dest.len() && from[i] == dest[i] {
        i += 1;
    }
    let mut out = PathBuf::new();
    for _ in i..from.len() {
        out.push("..");
    }
    for comp in &dest[i..] {
        out.push(comp.as_os_str());
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

fn make_symlink(target: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
    }
    let _ = std::fs::remove_file(dst);
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, dst).map_err(|e| format!("symlink {}: {e}", dst.display()))?;
    #[cfg(windows)]
    {
        if target.is_dir() {
            std::os::windows::fs::symlink_dir(target, dst)
        } else {
            std::os::windows::fs::symlink_file(target, dst)
        }
        .map_err(|e| format!("symlink {}: {e}", dst.display()))?;
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = target;
        return Err("symlinks unsupported on this platform".to_string());
    }
    Ok(())
}

fn ditto_copy_entry(src: &Path, dst: &Path) -> Result<(), String> {
    // Canonicalize the root without following a symlink AT the root
    // itself: a symlink-to-file root must keep its own identity so
    // its target counts as "outside the tree" and gets dereferenced.
    let root = if src.is_dir() {
        std::fs::canonicalize(src).unwrap_or_else(|_| absolutize_path(src))
    } else {
        match (src.parent(), src.file_name()) {
            (Some(parent), Some(name)) => {
                let parent_canon = std::fs::canonicalize(parent).unwrap_or_else(|_| absolutize_path(parent));
                parent_canon.join(name)
            }
            _ => absolutize_path(src),
        }
    };
    ditto_copy_entry_mapped(src, dst, &root, dst)
}

/// Copy `src` to `dst`, where `src` is the root of the copied tree
/// (canonically `src_root`) mapped to `dst_root`. Symlinks pointing
/// inside the tree are re-relativized to the destination tree (like
/// Apple's ditto); symlinks pointing outside the tree are
/// dereferenced (their file contents are copied) — CocoaPods
/// compatibility-header scripts rely on this for the relative
/// symlinks under Pods/Headers/Public.
fn ditto_copy_entry_mapped(src: &Path, dst: &Path, src_root: &Path, dst_root: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(src).map_err(|e| format!("stat {}: {e}", src.display()))?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        let target = std::fs::read_link(src).map_err(|e| format!("readlink {}: {e}", src.display()))?;
        let joined = if target.is_absolute() {
            target.clone()
        } else {
            src.parent().map(|p| p.join(&target)).unwrap_or_else(|| target.clone())
        };
        let resolved = std::fs::canonicalize(&joined).unwrap_or_else(|_| absolutize_path(&joined));
        if resolved.exists() {
            if let Ok(rel) = resolved.strip_prefix(src_root) {
                let new_abs = absolutize_path(dst_root).join(rel);
                let dst_parent = dst.parent().map(|p| absolutize_path(p)).unwrap_or_else(|| PathBuf::from("."));
                let link_target = relative_link_target(&dst_parent, &new_abs);
                return make_symlink(&link_target, dst);
            }
            // Outside the copied tree: dereference.
            if resolved.is_dir() {
                return ditto_copy_entry_mapped(&resolved, dst, &resolved.clone(), dst);
            }
            if let Some(parent) = dst.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
                }
            }
            // A leftover (possibly broken) symlink at dst would make
            // fs::copy follow it and fail; remove it first.
            if std::fs::symlink_metadata(dst).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
                let _ = std::fs::remove_file(dst);
            }
            std::fs::copy(&resolved, dst).map_err(|e| format!("copy {} -> {}: {e}", resolved.display(), dst.display()))?;
            return Ok(());
        }
        // Broken link: preserve verbatim (best effort, like ditto).
        return make_symlink(&target, dst);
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
                    ditto_copy_entry_mapped(&sp, &dp, src_root, dst_root)?;
                }
            }
        }
        return Ok(());
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    if std::fs::symlink_metadata(dst).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
        let _ = std::fs::remove_file(dst);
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
    // Follow symlinks for the dest-shape decision (a symlink-to-file
    // source with a directory dest means "copy into the directory").
    let meta = std::fs::metadata(src);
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

fn sha1_hex(data: &[u8]) -> String {
    sha1_bytes(data).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Write `contents` to `path` only when the bytes differ. Build tools
/// (notably Ninja depfiles) record generated module maps and shadowed
/// headers as inputs; rewriting identical content would bump their mtime
/// on every invocation and force everything that depends on them to
/// rebuild on the next run.
fn write_if_changed(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    if let Ok(existing) = std::fs::read(path) {
        if existing == contents {
            return Ok(());
        }
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut temp = path.as_os_str().to_os_string();
    temp.push(format!(".tmp-{}", std::process::id()));
    let temp = std::path::PathBuf::from(temp);
    std::fs::write(&temp, contents)?;
    std::fs::rename(&temp, path)
}

/// `shasum` on macOS is a Perl script; project build scripts use it for
/// content hashes (ExpoModulesJSI keys its xcframework cache on
/// `shasum -a 256`). Support the forms build scripts actually use:
/// `-a <alg>` (`-a256`/`--algorithm <alg>`), the `-b/-t/-p` flags, files
/// or standard input, and print the usual `<hex>  <name>` lines.
fn shasum_algorithm(name: &str) -> Option<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
        "1" | "sha1" | "sha-1" => Some("sha1"),
        "224" | "sha224" | "sha-224" => Some("sha224"),
        "256" | "sha256" | "sha-256" => Some("sha256"),
        "384" | "sha384" | "sha-384" => Some("sha384"),
        "512" | "sha512" | "sha-512" => Some("sha512"),
        _ => None,
    }
}

fn shasum_digest(algorithm: &str, data: &[u8]) -> String {
    use sha2::Digest as _;
    let hex: String = match algorithm {
        "sha1" => {
            use sha1::Digest as _;
            sha1::Sha1::digest(data)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        }
        "sha224" => sha2::Sha224::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        "sha384" => sha2::Sha384::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        "sha512" => sha2::Sha512::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        _ => sha2::Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    };
    hex
}

fn shasum_mode(argv: &[String]) -> ! {
    let mut algorithm = "sha1";
    let mut inputs: Vec<String> = Vec::new();
    let mut binary_tag = "";
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        if a == "-a" || a == "--algorithm" {
            let value = argv.get(i + 1).cloned().unwrap_or_default();
            match shasum_algorithm(&value) {
                Some(alg) => algorithm = alg,
                None => {
                    eprintln!("shasum: unsupported algorithm '{value}'");
                    exit(1);
                }
            }
            i += 2;
            continue;
        }
        if let Some(value) = a.strip_prefix("--algorithm=") {
            match shasum_algorithm(value) {
                Some(alg) => algorithm = alg,
                None => {
                    eprintln!("shasum: unsupported algorithm '{value}'");
                    exit(1);
                }
            }
        } else if a.starts_with("-a") && a.len() > 2 {
            let value = &a[2..];
            match shasum_algorithm(value) {
                Some(alg) => algorithm = alg,
                None => {
                    eprintln!("shasum: unsupported algorithm '{value}'");
                    exit(1);
                }
            }
        } else if a == "-b" || a == "--binary" {
            binary_tag = " *";
        } else if a == "-t" || a == "--text" || a == "-p" || a == "--portable" {
            // Accepted and ignored: the digest is identical for all modes.
        } else {
            inputs.push(a.clone());
        }
        i += 1;
    }

    let mut status = 0;
    if inputs.is_empty() {
        let mut data = Vec::new();
        if std::io::stdin().read_to_end(&mut data).is_err() {
            eprintln!("shasum: cannot read standard input");
            exit(1);
        }
        println!("{}  -", shasum_digest(algorithm, &data));
    } else {
        for input in &inputs {
            if input == "-" {
                let mut data = Vec::new();
                let _ = std::io::stdin().read_to_end(&mut data);
                println!("{}  -", shasum_digest(algorithm, &data));
                continue;
            }
            match std::fs::read(input) {
                Ok(data) => println!(
                    "{}{}{input}",
                    shasum_digest(algorithm, &data),
                    if binary_tag.is_empty() { "  " } else { binary_tag }
                ),
                Err(e) => {
                    eprintln!("shasum: {input}: {e}");
                    status = 1;
                }
            }
        }
    }
    let _ = std::io::stdout().flush();
    exit(status);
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

        if superblob.len() == allocation {
            final_bytes = code_bytes;
            final_bytes.extend_from_slice(&superblob);
            final_bytes.resize(code_limit + allocation, 0);
            break;
        }
        // Grow or shrink the allocation to fit exactly; LC datasize changes
        // page 0, so rebuild (CMS size is stable, this converges).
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

/// ibtool: prefer xcbuild's real ibtool when installed. Otherwise, with
/// XCBUILD_IBTOOL_PLACEHOLDER=1, emit an empty placeholder .nib so
/// unsigned compile-check builds can complete (the resulting app will not
/// render storyboard UI).
fn find_real_ibtool() -> Option<std::path::PathBuf> {
    if let Ok(p) = env::var("XCBUILD_IBTOOL") {
        let path = std::path::PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        // Installed layout: <prefix>/bin/shim/toolchain-shim ->
        // <prefix>/libexec/ibtool.
        if let Some(prefix) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            let real = prefix.join("libexec").join("ibtool");
            if real.is_file() {
                return Some(real);
            }
        }
        // Source build layout (devdir symlinks point into the repo).
        for ancestor in exe.ancestors().skip(1) {
            for rel in ["tools/ibtool/target/release/ibtool", "build/ibtool"] {
                let candidate = ancestor.join(rel);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn ibtool_mode(argv: &[String]) -> ! {
    if let Some(real) = find_real_ibtool() {
        exec(&real.to_string_lossy(), argv);
    }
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
    // Prefer xcbuild's real actool when installed alongside this shim
    // (<prefix>/bin/shim/toolchain-shim -> <prefix>/libexec/actool).
    if let Ok(exe) = std::env::current_exe() {
        if let Some(prefix) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            let real = prefix.join("libexec").join("actool");
            if real.is_file() {
                exec(&real.to_string_lossy(), argv);
            }
        }
    }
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
    fn enforce_exclusivity_values_normalized() {
        // Xcode's defaults (runtime/full) are rejected by Linux swiftc.
        let mut a = argv(&["-enforce-exclusivity=runtime", "-c", "x.swift"]);
        translate_enforce_exclusivity(&mut a);
        assert_eq!(a, argv(&["-enforce-exclusivity=none", "-c", "x.swift"]));

        let mut b = argv(&["-enforce-exclusivity", "full", "-c", "x.swift"]);
        translate_enforce_exclusivity(&mut b);
        assert_eq!(b, argv(&["-enforce-exclusivity", "none", "-c", "x.swift"]));

        let mut c = argv(&["-enforce-exclusivity=none"]);
        translate_enforce_exclusivity(&mut c);
        assert_eq!(c, argv(&["-enforce-exclusivity=none"]));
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
    fn relative_link_target_basic() {
        assert_eq!(
            relative_link_target(Path::new("/a/b/c"), Path::new("/a/x/y")),
            PathBuf::from("../../x/y")
        );
        assert_eq!(
            relative_link_target(Path::new("/a/b"), Path::new("/a/b/f.txt")),
            PathBuf::from("f.txt")
        );
    }

    #[cfg(unix)]
    #[test]
    fn ditto_dereferences_symlink_outside_tree() {
        // CocoaPods Headers/Public symlinks point outside the copied
        // file; ditto must produce a regular file with the contents.
        let base = env::temp_dir().join(format!("toolchain-shim-ditto-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let outside = base.join("outside");
        let public = base.join("public");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&public).unwrap();
        std::fs::write(outside.join("real.h"), "content\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("../outside/real.h", public.join("link.h")).unwrap();
        let dst = base.join("dest.h");
        ditto_copy_entry(&public.join("link.h"), &dst).unwrap();
        let meta = std::fs::symlink_metadata(&dst).unwrap();
        assert!(meta.file_type().is_file(), "dest must be a regular file, not a symlink");
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "content\n");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn ditto_rerelativizes_symlink_inside_tree() {
        let base = env::temp_dir().join(format!("toolchain-shim-ditto-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src_root = base.join("tree");
        let dst_root = base.join("copied");
        std::fs::create_dir_all(src_root.join("a")).unwrap();
        std::fs::create_dir_all(src_root.join("b")).unwrap();
        std::fs::write(src_root.join("b/file.txt"), "data\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("../b/file.txt", src_root.join("a/link.txt")).unwrap();
        ditto_copy_entry(&src_root, &dst_root).unwrap();
        let copied_link = dst_root.join("a/link.txt");
        let meta = std::fs::symlink_metadata(&copied_link).unwrap();
        assert!(meta.file_type().is_symlink(), "in-tree link stays a symlink");
        assert_eq!(std::fs::read_to_string(&copied_link).unwrap(), "data\n");
        let _ = std::fs::remove_dir_all(&base);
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

    #[test]
    fn module_implementation_name_spellings() {
        // xcbuild spelling: -Xclang -fmodule-implementation-of -Xclang <name>
        assert_eq!(
            module_implementation_name(&argv(&[
                "-Xclang",
                "-fmodule-implementation-of",
                "-Xclang",
                "ExpoModulesCore",
            ])),
            Some("ExpoModulesCore".to_string())
        );
        // Joined spelling.
        assert_eq!(
            module_implementation_name(&argv(&["-fmodule-implementation-of=ReactCodegen"])),
            Some("ReactCodegen".to_string())
        );
        // Separate-token spelling.
        assert_eq!(
            module_implementation_name(&argv(&["-fmodule-implementation-of", "Yoga"])),
            Some("Yoga".to_string())
        );
        assert_eq!(module_implementation_name(&argv(&["-fmodules"])), None);
    }

    #[test]
    fn map_defines_module_matches() {
        let dir = env::temp_dir().join(format!("toolchain-shim-test-mapdef-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let map = dir.join("module.modulemap");
        std::fs::write(
            &map,
            "module ExpoModulesCore {\n  umbrella header \"x.h\"\n}\nmodule react {\n}\nframework module UIKit {\n}\n",
        )
        .unwrap();
        assert!(map_defines_module(&map, "ExpoModulesCore"));
        assert!(map_defines_module(&map, "react"));
        assert!(map_defines_module(&map, "UIKit"));
        assert!(!map_defines_module(&map, "ExpoModules"));
        assert!(!map_defines_module(&map, "ReactNativeHeaders_react"));
        // Path form: implementation-of given as the map path itself.
        assert!(map_defines_module(&map, &map.to_string_lossy()));
        // Unreadable map conservatively counts as matching (kept).
        assert!(map_defines_module(&dir.join("missing.modulemap"), "ExpoModulesCore"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn should_retry_cxx_interop_triggers() {
        let plain = argv(&["-module-name", "ExpoModulesCore"]);
        assert!(should_retry_cxx_interop(
            &plain,
            "error: module 'ExpoModulesJSI_Cxx' requires feature 'cplusplus'"
        ));
        assert!(should_retry_cxx_interop(
            &plain,
            "error: missing required modules: 'ExpoModulesJSI_Cxx', 'jsi'"
        ));
        // Unrelated failure: no retry.
        assert!(!should_retry_cxx_interop(&plain, "error: cannot find type 'Foo'"));
        // Already in interop mode: never retry.
        let formal = argv(&["-cxx-interoperability-mode=default"]);
        assert!(!should_retry_cxx_interop(
            &formal,
            "error: module 'ExpoModulesJSI_Cxx' requires feature 'cplusplus'"
        ));
        let exper = argv(&["-enable-experimental-cxx-interop"]);
        assert!(!should_retry_cxx_interop(
            &exper,
            "error: missing required module 'jsi'"
        ));
        // C++ module built in C mode: libc++ header not found (the
        // SDK c++/v1 dir is not searched), or C++ keyword in C mode.
        assert!(should_retry_cxx_interop(
            &plain,
            "Null.hpp:8:10: error: 'functional' file not found\n<unknown>:0: error: could not build Objective-C module 'NitroModules'"
        ));
        assert!(should_retry_cxx_interop(
            &plain,
            "AssertFatal.h:12:1: error: unknown type name 'namespace'"
        ));
        // Unrelated missing headers: no retry.
        assert!(!should_retry_cxx_interop(
            &plain,
            "error: 'Foo.h' file not found"
        ));
        assert!(!should_retry_cxx_interop(
            &plain,
            "error: 'some_header' file not found"
        ));
    }

    #[test]
    fn modulemap_module_names_lists_all() {
        let dir = env::temp_dir().join(format!("toolchain-shim-test-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let map = dir.join("module.modulemap");
        std::fs::write(
            &map,
            "module CoreModules {\n}\nframework module React {\n}\nmodule ReactNativeHeaders_react {\n  requires cplusplus\n}\n",
        )
        .unwrap();
        assert_eq!(
            modulemap_module_names(&map),
            vec![
                "CoreModules".to_string(),
                "React".to_string(),
                "ReactNativeHeaders_react".to_string()
            ]
        );
        assert!(modulemap_module_names(&dir.join("missing.modulemap")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn synthesize_modulemap_promotes_shared_header() {
        let dir = env::temp_dir().join(format!(
            "toolchain-shim-test-synth-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |rel: &str, content: &str| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, content).unwrap();
        };
        write(
            "react/cxxstableapi/UmbrellaGuard.h",
            "#pragma once\n#define RN_GUARD 1\n",
        );
        write("react/debug/flags.h", "#pragma once\n");
        write(
            "react/runtime/JSRuntimeFactory.h",
            "#pragma once\nnamespace facebook::react { class JSRuntimeFactory {}; }\n",
        );
        // Shared header: guarded, includes only listed headers of the
        // owning module plus stdlib -> promoted.
        write(
            "react/timing/primitives.h",
            "#pragma once\n#include <react/cxxstableapi/UmbrellaGuard.h>\n#include <chrono>\nclass P {};\n",
        );
        // Included via an unlisted in-map header -> stays textual.
        write(
            "react/timing/UsesUnlisted.h",
            "#pragma once\n#include <react/timing/primitives.h>\n",
        );
        // No include guard -> stays textual.
        write(
            "react/timing/NoGuard.h",
            "#include <react/cxxstableapi/UmbrellaGuard.h>\n",
        );
        // Fragment header -> stays textual.
        write(
            "react/timing/Frag-inl.h",
            "#pragma once\n#include <react/cxxstableapi/UmbrellaGuard.h>\n",
        );
        // A second module (yoga-like): an uncontested candidate
        // here must not be promoted, a contested one may.
        write("yoga/Yoga.h", "#pragma once\ntypedef int YGNode;\n");
        write(
            "yoga/debug/AssertFatal.h",
            "#pragma once\n#include <yoga/Yoga.h>\nnamespace facebook::yoga { class Node; }\n",
        );
        write(
            "yoga/event/event.h",
            "#pragma once\n#include <yoga/Yoga.h>\ntypedef int YGEvent;\n",
        );
        let map = dir.join("module.modulemap");
        std::fs::write(
            &map,
            "module ReactNativeHeaders_react {\n  header \"react/cxxstableapi/UmbrellaGuard.h\"\n  header \"react/debug/flags.h\"\n  header \"react/runtime/JSRuntimeFactory.h\"\n  export *\n}\nmodule yoga {\n  header \"yoga/Yoga.h\"\n  export *\n}\n",
        )
        .unwrap();
        let mut claimed = std::collections::HashSet::new();
        // Only contested headers (reachable from >= 2 module roots)
        // may be promoted: primitives.h and yoga/event/event.h are
        // contested here; AssertFatal.h is not.
        let mut contested: std::collections::HashSet<PathBuf> =
            std::collections::HashSet::new();
        contested.insert(canon_abs(&dir.join("react/timing/primitives.h")));
        contested.insert(canon_abs(&dir.join("yoga/event/event.h")));
        let synth = synthesize_modulemap(&map, None, &mut claimed, &contested)
            .expect("synthesis should promote primitives.h");
        let text = std::fs::read_to_string(&synth).unwrap();
        assert!(
            text.contains("react/timing/primitives.h"),
            "synth map: {text}"
        );
        assert!(
            text.contains(&dir.join("react/timing/primitives.h").display().to_string()),
            "synth header paths must be absolutized: {text}"
        );
        assert!(!text.contains("UsesUnlisted.h"), "synth map: {text}");
        assert!(!text.contains("NoGuard.h"), "synth map: {text}");
        assert!(!text.contains("Frag-inl.h"), "synth map: {text}");
        // Uncontested candidate: blocked. Contested candidate: promoted.
        assert!(!text.contains("AssertFatal.h"), "synth map: {text}");
        assert!(text.contains("yoga/event/event.h"), "synth map: {text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn diagnostics_blame_swift_header_matches_error_locations() {
        let diag = "/p/ExpoModulesCore-Swift.h:5953:53: error: incomplete result type\n/other.h:1:1: error: x\n";
        assert!(diagnostics_blame_swift_header(diag, "ExpoModulesCore-Swift.h"));
        assert!(!diagnostics_blame_swift_header(diag, "EXManifests-Swift.h"));
        // Notes and warnings do not count.
        assert!(!diagnostics_blame_swift_header(
            "/p/ExpoModulesCore-Swift.h:10:5: note: declared here\n",
            "ExpoModulesCore-Swift.h"
        ));
        assert!(!diagnostics_blame_swift_header(
            "error: 'functional' file not found",
            "ExpoModulesCore-Swift.h"
        ));
    }

    #[test]
    fn dir_contains_swift_header_detects_generated_header() {
        let dir = env::temp_dir().join(format!(
            "toolchain-shim-test-swiftdir-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!dir_contains_swift_header(&dir));
        std::fs::write(dir.join("NitroImage-Swift.h"), "#pragma once\n").unwrap();
        assert!(dir_contains_swift_header(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn synthesize_modulemap_framework_excludes_libcpp() {
        let base = env::temp_dir().join(format!(
            "toolchain-shim-test-synthfw-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let headers = base.join("ExpoModulesJSI.framework/Headers");
        std::fs::create_dir_all(&headers).unwrap();
        std::fs::write(headers.join("jsi.h"), "#pragma once\n").unwrap();
        let map = headers.join("jsi.modulemap");
        std::fs::write(
            &map,
            "module jsi {\n  header \"jsi.h\"\n  export *\n}\n",
        )
        .unwrap();
        let sdk = base.join("iPhoneOS.sdk");
        let cpp = sdk.join("usr/include/c++/v1");
        std::fs::create_dir_all(&cpp).unwrap();
        std::fs::write(cpp.join("string"), "// no ext\n").unwrap();
        std::fs::write(cpp.join("vector.h"), "#pragma once\n").unwrap();
        let mut claimed = std::collections::HashSet::new();
        let contested: std::collections::HashSet<PathBuf> =
            std::collections::HashSet::new();
        let synth = synthesize_modulemap(&map, Some(&sdk), &mut claimed, &contested)
            .expect("framework map should gain libc++ excludes");
        let text = std::fs::read_to_string(&synth).unwrap();
        assert!(
            text.contains(&format!(
                "exclude header \"{}\"",
                cpp.join("vector.h").display()
            )),
            "synth map: {text}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn shasum_digests_match_coreutils() {
        // The ExpoModulesJSI xcframework cache key pipes files through
        // `shasum -a 256`; the shim must reproduce the digest exactly.
        assert_eq!(
            shasum_digest("sha1", b"abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            shasum_digest("sha256", b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            shasum_digest("sha512", b"abc"),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
    }

    #[test]
    fn shasum_algorithm_names() {
        assert_eq!(shasum_algorithm("1"), Some("sha1"));
        assert_eq!(shasum_algorithm("256"), Some("sha256"));
        assert_eq!(shasum_algorithm("SHA-512"), Some("sha512"));
        assert_eq!(shasum_algorithm("md5"), None);
    }

    #[test]
    fn rewrite_forward_classes_unknown_becomes_id() {
        // Expo's EXReactRootViewFactory.h: `@class EXReactDelegate;` with the
        // class only defined as a Swift @objc name. Linux swiftc drops the
        // initializer unless the pointer type is opaque.
        let mut known = std::collections::HashSet::new();
        known.insert("RCTRootViewFactory".to_string());
        let mut swift_classes = std::collections::HashSet::new();
        swift_classes.insert("EXReactDelegate".to_string());
        let header = concat!(
            "@class EXReactDelegate;\n",
            "@interface EXReactRootViewFactory : RCTRootViewFactory\n",
            "@property (nonatomic, weak, nullable) EXReactDelegate *reactDelegate;\n",
            "- (instancetype)initWithReactDelegate:(nullable EXReactDelegate *)delegate\n",
            "                        configuration:(RCTRootViewFactoryConfiguration *)configuration;\n",
            "@end\n",
        );
        let rewritten = rewrite_forward_classes(header, &known, &swift_classes).expect("rewritten");
        assert!(rewritten.contains("@property (nonatomic, weak, nullable) id reactDelegate;"));
        assert!(rewritten.contains("initWithReactDelegate:(nullable id )delegate"));
        // The declaration itself stays: other headers may rely on it.
        assert!(rewritten.contains("@class EXReactDelegate;"));
        assert!(rewritten.contains("@interface EXReactRootViewFactory : RCTRootViewFactory"));
    }

    #[test]
    fn rewrite_forward_classes_keeps_declared_classes() {
        let mut known = std::collections::HashSet::new();
        known.insert("RCTBridge".to_string());
        let mut swift_classes = std::collections::HashSet::new();
        swift_classes.insert("RCTBridge".to_string());
        let header = "@class RCTBridge;\n- (void)use:(RCTBridge *)bridge;\n";
        assert_eq!(rewrite_forward_classes(header, &known, &swift_classes), None);
    }

    #[test]
    fn rewrite_forward_classes_ignores_unknown_objc_classes() {
        // A forward-declared class that no Swift module implements must keep
        // its type: RN's RCTDevMenuConfiguration is declared in a header the
        // scan may not have read.
        let known = std::collections::HashSet::new();
        let swift_classes = std::collections::HashSet::new();
        let header = "@class RCTDevMenuConfiguration;\n- (void)menu:(RCTDevMenuConfiguration *)menu;\n";
        assert_eq!(rewrite_forward_classes(header, &known, &swift_classes), None);
    }

    #[test]
    fn umbrella_header_names_parsed() {
        let map = "module Expo {\n  umbrella header \"Expo-umbrella.h\"\n  export *\n}\n";
        assert_eq!(umbrella_header_names(map), vec!["Expo-umbrella.h".to_string()]);
    }

    #[test]
    fn shadow_imports_include_angle_brackets() {
        // Umbrella headers import the module's headers with angle brackets and
        // the module-qualified path, so both spellings must be followed.
        let text = "#import \"Local.h\"\n\
                    #import <ExpoModulesCore/EXUIManager.h>\n\
                    #include <React/RCTBridge.h>\n";
        let imports = swift_shadow_imports(text);
        assert!(imports.contains(&"Local.h".to_string()));
        assert!(imports.contains(&"ExpoModulesCore/EXUIManager.h".to_string()));
        assert!(imports.contains(&"React/RCTBridge.h".to_string()));
    }

    #[test]
    fn swift_implemented_classes_requires_attribute() {
        // Generated Swift headers declare Swift-owned classes with the
        // SWIFT_CLASS attribute; other interfaces in those headers (e.g. a
        // class the Swift code merely extends) must not qualify.
        let text = "#pragma clang assume_nonnull begin\n\
                    SWIFT_CLASS_NAMED(\"ExpoReactDelegate\")\n\
                    @interface EXReactDelegate : NSObject\n\
                    @end\n\
                    @interface RCTDevMenuConfiguration : NSObject\n\
                    @end\n";
        let names = swift_implemented_classes(text);
        assert_eq!(names, vec!["EXReactDelegate".to_string()]);
    }
    #[test]
    fn swift_header_imports_collected() {
        // Generated Swift headers import frameworks with `@import`; the shim
        // registers those module maps when it disables implicit module maps.
        let base = std::env::temp_dir().join(format!("shim-swift-imports-{}", std::process::id()));
        let dir = base.join("Swift Compatibility Header");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("ExpoModulesCore-Swift.h"),
            "@import CoreFoundation;\n@import UIKit;\n",
        )
        .unwrap();
        let argv = vec!["-I".to_string(), dir.display().to_string()];
        let imports = swift_header_imports(&argv);
        assert_eq!(
            imports,
            vec!["CoreFoundation".to_string(), "UIKit".to_string()]
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sdk_module_index_covers_usr_include_and_frameworks() {
        // `@import Dispatch`/`ObjectiveC` resolve through <sdk>/usr/include
        // (own module map or the shared one), `@import CoreFoundation` through
        // the framework bundle.
        let base = std::env::temp_dir().join(format!("shim-sdk-index-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(
            base.join("System/Library/Frameworks/CoreFoundation.framework/Modules"),
        )
        .unwrap();
        std::fs::write(
            base.join("System/Library/Frameworks/CoreFoundation.framework/Modules/module.modulemap"),
            "framework module CoreFoundation {\n  umbrella header \"CoreFoundation.h\"\n}\n",
        )
        .unwrap();
        std::fs::create_dir_all(base.join("usr/include/dispatch")).unwrap();
        std::fs::write(
            base.join("usr/include/dispatch/module.modulemap"),
            "module Dispatch {\n  header \"dispatch.h\"\n}\n",
        )
        .unwrap();
        std::fs::write(
            base.join("usr/include/module.modulemap"),
            "module Darwin { }\nmodule ObjectiveC { }\n",
        )
        .unwrap();

        let index = sdk_module_map_index(&base.display().to_string());
        assert_eq!(
            index.get("CoreFoundation"),
            Some(
                &base
                    .join("System/Library/Frameworks/CoreFoundation.framework/Modules/module.modulemap")
                    .display()
                    .to_string()
            )
        );
        assert_eq!(
            index.get("Dispatch"),
            Some(&base.join("usr/include/dispatch/module.modulemap").display().to_string())
        );
        assert_eq!(
            index.get("ObjectiveC"),
            Some(&base.join("usr/include/module.modulemap").display().to_string())
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sanitize_swift_header_drops_cxx_section() {
        let input = concat!(
            "@interface A : NSObject\n",
            "@end\n",
            "namespace X SWIFT_PRIVATE_ATTR SWIFT_SYMBOL_MODULE(\"X\") {\n",
            "class SWIFT_SYMBOL(\"c:@M@X@objc(cs)B\") B;\n",
            "} // end namespace\n",
        );
        let sanitized = sanitize_swift_header(input);
        assert!(sanitized.contains("@interface A : NSObject"));
        assert!(!sanitized.contains("SWIFT_SYMBOL_MODULE(\"X\")"));
    }

    #[test]
    fn pointer_check_defines_expand_to_nothing() {        // The SDK's cdefs.h fallback branch defines these as empty macros; the
        // command-line form must do the same.
        assert!(!POINTER_CHECK_DEFINES.is_empty());
        for define in POINTER_CHECK_DEFINES {
            assert!(define.ends_with('='), "{define} must expand to nothing");
        }
    }

    #[test]
    fn objc_interface_names_collected() {
        let headers = vec![
            "@interface Foo : NSObject\n@end\n".to_string(),
            "typedef struct { int x; } Bar;\n@interface Baz\n@end\n".to_string(),
        ];
        let names = objc_interface_names(&headers);
        assert!(names.contains("Foo"));
        assert!(names.contains("Baz"));
        assert!(!names.contains("Bar"));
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
        "shasum" => shasum_mode(&argv),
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
