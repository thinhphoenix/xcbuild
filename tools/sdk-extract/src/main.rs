//! sdk-extract: extract a usable DEVELOPER_DIR tree from an Xcode `.xip`
//! installer on Linux, with no macOS tools involved.
//!
//! Pipeline:
//!   1. Parse the xar container and locate the uncompressed `Content` entry.
//!   2. Decode the pbzx stream (16 MiB decompressed chunks; a chunk whose
//!      uncompressed and compressed sizes are equal is stored raw) into a
//!      temporary cpio archive.
//!   3. Index the cpio archive (Apple `odc` variant: 76-byte headers, octal
//!      fields, no padding anywhere).
//!   4. Extract the selected subtrees (Platforms, Toolchains, version.plist).
//!
//! Hardlink semantics of Apple's odc cpio (learned the hard way): every
//! entry carries a full-size data block in the stream, but only the FIRST
//! occurrence of an inode carries real data. Later occurrences carry a
//! `NULLcanary` + zeros block of the same size. GNU cpio and bsdtar both
//! materialize those placeholders as zero-filled files, so this extractor
//! resolves every selected path through the first occurrence (carrier) of
//! its (dev, ino) pair — even when the carrier lives outside the selected
//! subtree (e.g. iPhoneOS `Foundation.h` data lives in the MacOSX SDK entry).

use std::collections::HashMap;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::exit;

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("error: {msg}");
    exit(1);
}

// Platform-specific symlink/mode helpers. The Unix implementation lives
// in platform.rs and is only compiled on Unix targets, so
// `std::os::unix` never appears in code checked for Windows.
#[cfg(unix)]
mod platform;

#[cfg(windows)]
mod platform {
    use std::io;
    use std::path::Path;

    pub fn make_symlink(target: &str, link: &Path) -> io::Result<()> {
        let target_path = Path::new(target);
        let resolved = if target_path.is_absolute() {
            target_path.to_path_buf()
        } else {
            link.parent()
                .map(|p| p.join(target_path))
                .unwrap_or_else(|| target_path.to_path_buf())
        };
        if resolved.is_dir() {
            std::os::windows::fs::symlink_dir(target, link)
        } else {
            std::os::windows::fs::symlink_file(target, link)
        }
    }

    pub fn set_file_mode(_path: &Path, _mode: u32) {}
}

#[cfg(not(any(unix, windows)))]
mod platform {
    use std::io;
    use std::path::Path;

    pub fn make_symlink(_target: &str, _link: &Path) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "symlinks unsupported on this platform",
        ))
    }

    pub fn set_file_mode(_path: &Path, _mode: u32) {}
}

fn read_exact(r: &mut impl Read, buf: &mut [u8], what: &str) -> Result<(), String> {
    r.read_exact(buf)
        .map_err(|e| format!("failed to read {what}: {e}"))
}

// ---------- xar ----------

struct XarEntry {
    #[allow(dead_code)]
    name: String,
    offset: u64, // absolute offset in the .xip file
    length: u64, // stored length
}

fn tag_text(seg: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let s = seg.find(&open)? + open.len();
    let e = seg.find(&close)?;
    Some(seg[s..e].to_string())
}

fn parse_xar_content_entry(xip: &Path) -> Result<XarEntry, String> {
    let mut f = File::open(xip).map_err(|e| format!("open {}: {e}", xip.display()))?;
    let mut head = [0u8; 28];
    read_exact(&mut f, &mut head, "xar header")?;
    let magic = u32::from_be_bytes(head[0..4].try_into().unwrap());
    if magic != 0x7861_7221 {
        return Err(format!("not a xar archive (magic {magic:08x})"));
    }
    let hdr_size = u16::from_be_bytes(head[4..6].try_into().unwrap()) as u64;
    let toc_comp = u64::from_be_bytes(head[8..16].try_into().unwrap());
    f.seek(SeekFrom::Start(hdr_size))
        .map_err(|e| e.to_string())?;
    let mut toc_data = vec![0u8; toc_comp as usize];
    read_exact(&mut f, &mut toc_data, "xar TOC")?;
    let mut dec = flate2::read::ZlibDecoder::new(&toc_data[..]);
    let mut toc = String::new();
    dec.read_to_string(&mut toc)
        .map_err(|e| format!("inflate xar TOC: {e}"))?;

    // Each <file ...>...</file> segment describes one stored entry.
    let mut pos = 0;
    while let Some(s) = toc[pos..].find("<file ") {
        let seg_start = pos + s;
        let Some(e) = toc[seg_start..].find("</file>") else {
            break;
        };
        let seg = &toc[seg_start..seg_start + e];
        pos = seg_start + e + 7;
        let Some(name) = tag_text(seg, "name") else {
            continue;
        };
        if name != "Content" {
            continue;
        }
        let offset: u64 = tag_text(seg, "offset")
            .and_then(|v| v.parse().ok())
            .ok_or("Content entry missing offset")?;
        let length: u64 = tag_text(seg, "length")
            .and_then(|v| v.parse().ok())
            .ok_or("Content entry missing length")?;
        // TOC offsets are relative to the heap, which begins right after
        // the compressed TOC (header + TOC).
        return Ok(XarEntry {
            name,
            offset: hdr_size + toc_comp + offset,
            length,
        });
    }
    Err("Content entry not found in xar TOC".to_string())
}

// ---------- pbzx -> payload.cpio (temp file) ----------

fn decode_pbzx(xip: &Path, entry: &XarEntry, dst: &Path) -> Result<(), String> {
    let mut f = File::open(xip).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(entry.offset))
        .map_err(|e| e.to_string())?;
    let mut limited = f.take(entry.length);

    let mut magic = [0u8; 4];
    read_exact(&mut limited, &mut magic, "pbzx magic")?;
    if &magic != b"pbzx" {
        return Err("Content entry is not a pbzx stream".to_string());
    }
    let mut rest = [0u8; 8];
    read_exact(&mut limited, &mut rest, "pbzx file header")?;

    let mut out = File::create(dst).map_err(|e| e.to_string())?;
    let mut idx: u64 = 0;
    loop {
        let mut hdr = [0u8; 16];
        match limited.read_exact(&mut hdr) {
            Ok(()) => {}
            Err(ref e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.to_string()),
        }
        let usize = u64::from_be_bytes(hdr[0..8].try_into().unwrap());
        let csize = u64::from_be_bytes(hdr[8..16].try_into().unwrap());
        if usize == 0 && csize == 0 {
            break; // end marker
        }
        let mut comp = vec![0u8; csize as usize];
        read_exact(&mut limited, &mut comp, "pbzx chunk data")?;
        if usize == csize {
            out.write_all(&comp).map_err(|e| e.to_string())?;
        } else {
            let mut dec = xz2::read::XzDecoder::new(&comp[..]);
            let mut buf = Vec::with_capacity(usize as usize);
            dec.read_to_end(&mut buf)
                .map_err(|e| format!("xz decode chunk {idx}: {e}"))?;
            if buf.len() as u64 != usize {
                return Err(format!(
                    "chunk {idx}: decoded {} bytes, header says {usize}",
                    buf.len()
                ));
            }
            out.write_all(&buf).map_err(|e| e.to_string())?;
        }
        idx += 1;
        if idx % 100 == 0 {
            eprintln!("  pbzx chunk {idx} ...");
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    eprintln!("pbzx done: {idx} chunks");
    Ok(())
}

// ---------- cpio (Apple odc variant) ----------

#[derive(Clone)]
struct CpioEntry {
    name: String,
    dev: u32,
    ino: u32,
    mode: u32,
    nlink: u32,
    size: u64,
    data_offset: u64, // absolute offset of this entry's data block in payload.cpio
}

fn octal_field(b: &[u8]) -> Result<u32, String> {
    let s = std::str::from_utf8(b).map_err(|_| "non-utf8 octal field")?;
    u32::from_str_radix(s.trim(), 8).map_err(|e| format!("bad octal field {s:?}: {e}"))
}

fn index_cpio(payload: &Path) -> Result<(Vec<CpioEntry>, HashMap<(u32, u32), usize>), String> {
    let mut f = File::open(payload).map_err(|e| e.to_string())?;
    let mut entries: Vec<CpioEntry> = Vec::new();
    let mut carrier_of: HashMap<(u32, u32), usize> = HashMap::new();
    loop {
        let mut hdr = [0u8; 76];
        match f.read_exact(&mut hdr) {
            Ok(()) => {}
            Err(ref e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.to_string()),
        }
        if &hdr[0..6] != b"070707" {
            return Err(format!(
                "bad cpio magic {:?} at entry {}",
                &hdr[0..6],
                entries.len()
            ));
        }
        let dev = octal_field(&hdr[6..12])?;
        let ino = octal_field(&hdr[12..18])?;
        let mode = octal_field(&hdr[18..24])?;
        let nlink = octal_field(&hdr[36..42])?;
        let namesize = octal_field(&hdr[59..65])? as usize;
        let filesize = octal_field(&hdr[65..76])? as u64;
        let mut name_buf = vec![0u8; namesize];
        read_exact(&mut f, &mut name_buf, "cpio name")?;
        let name = String::from_utf8_lossy(&name_buf)
            .trim_end_matches('\0')
            .to_string();
        let data_offset = f.stream_position().map_err(|e| e.to_string())?;
        let my_idx = entries.len();
        carrier_of.entry((dev, ino)).or_insert(my_idx);
        entries.push(CpioEntry {
            name: name.clone(),
            dev,
            ino,
            mode,
            nlink,
            size: filesize,
            data_offset,
        });
        f.seek(SeekFrom::Current(filesize as i64))
            .map_err(|e| e.to_string())?;
        if name.ends_with("TRAILER!!!") {
            break;
        }
    }
    Ok((entries, carrier_of))
}

// ---------- selection & extraction ----------

fn map_output(name: &str, platforms: &[String]) -> Option<PathBuf> {
    if name == "./Xcode.app/Contents/version.plist" {
        return Some(PathBuf::from("version.plist"));
    }
    let plat_prefix = "./Xcode.app/Contents/Developer/Platforms/";
    if let Some(rest) = name.strip_prefix(plat_prefix) {
        let mut parts = rest.splitn(2, '/');
        let plat_dir = parts.next()?;
        let plat_name = plat_dir.strip_suffix(".platform").unwrap_or(plat_dir);
        if !platforms.is_empty() && !platforms.iter().any(|p| p == plat_name) {
            return None;
        }
        return Some(PathBuf::from("Platforms").join(rest));
    }
    let tool_prefix = "./Xcode.app/Contents/Developer/Toolchains/";
    if let Some(rest) = name.strip_prefix(tool_prefix) {
        return Some(PathBuf::from("Toolchains").join(rest));
    }
    None
}

fn copy_specs(src: &Path, dst: &Path) -> Result<u32, String> {
    let mut count = 0u32;
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((s, d)) = stack.pop() {
        for ent in fs::read_dir(&s).map_err(|e| e.to_string())? {
            let ent = ent.map_err(|e| e.to_string())?;
            let sp = ent.path();
            let dp = d.join(ent.file_name());
            let ft = ent.file_type().map_err(|e| e.to_string())?;
            if ft.is_dir() {
                stack.push((sp, dp));
            } else if ft.is_file() {
                let ext = sp.extension().and_then(|e| e.to_str()).unwrap_or("");
                if ext == "xcspec" || sp.file_name().map(|n| n == "BuiltInBuildRules.plist").unwrap_or(false) {
                    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
                    fs::copy(&sp, &dp).map_err(|e| e.to_string())?;
                    count += 1;
                }
            }
        }
    }
    // Flat BuiltInBuildRules.plist: the build-rules lookup expects it
    // directly under Library/Xcode/Specifications.
    let nested = src.join("BuildRules/BuiltInBuildRules.plist");
    if nested.exists() {
        fs::copy(&nested, dst.join("BuiltInBuildRules.plist")).map_err(|e| e.to_string())?;
    }
    Ok(count)
}

struct Args {
    xip: PathBuf,
    output: PathBuf,
    platforms: Vec<String>,
    specs: Option<PathBuf>,
    devdir: Option<PathBuf>,
    assemble_only: bool,
}

fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn parse_args() -> Args {
    let raw: Vec<OsString> = env::args_os().skip(1).collect();
    let mut xip: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut platforms: Vec<String> = Vec::new();
    let mut specs: Option<PathBuf> = None;
    let mut devdir: Option<PathBuf> = None;
    let mut assemble_only = false;
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let a = raw[i].to_string_lossy().to_string();
        let take = |i: &mut usize| -> PathBuf {
            *i += 1;
            raw.get(*i).map(PathBuf::from).unwrap_or_else(|| fail(format!("missing value for {a}")))
        };
        match a.as_str() {
            "--xip" => xip = Some(take(&mut i)),
            "--output" => output = Some(take(&mut i)),
            "--with-specs" => specs = Some(take(&mut i)),
            "--platforms" => {
                let v = take(&mut i).to_string_lossy().to_string();
                platforms = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            }
            "--assemble" | "--devdir" => {
                // Optional value: the devdir path (default ~/.local/xcbuild-devdir).
                let next = raw.get(i + 1).map(|v| v.to_string_lossy().to_string());
                match next {
                    Some(v) if !v.starts_with('-') => {
                        devdir = Some(PathBuf::from(v));
                        i += 1;
                    }
                    _ => devdir = Some(home_dir().join(".local/xcbuild-devdir")),
                }
            }
            "--assemble-only" => assemble_only = true,
            "--help" | "-h" => {
                println!("Usage: sdk-extract <Xcode.xip> [output-dir] [--devdir [dir]] [--platforms a,b,c] [--with-specs <Specifications dir>]");
                println!("       sdk-extract --assemble-only [sdk-dir] [--devdir [dir]]");
                println!();
                println!("Extracts the iOS SDK from an Xcode .xip on Linux (no macOS tools).");
                println!("  output-dir        defaults to ~/.local/xcbuild-sdk");
                println!("  --devdir [dir]    also assemble the shim DEVELOPER_DIR (default ~/.local/xcbuild-devdir)");
                println!("  --assemble-only   skip extraction, only assemble the devdir from sdk-dir");
                exit(0);
            }
            other if !other.starts_with('-') => positional.push(PathBuf::from(other)),
            _ => fail(format!("unknown argument: {a}")),
        }
        i += 1;
    }
    let mut positional = positional.into_iter();
    let xip = if assemble_only {
        xip.unwrap_or_default()
    } else {
        xip.or_else(|| positional.next()).unwrap_or_else(|| fail("missing Xcode .xip path"))
    };
    let output = output
        .or_else(|| positional.next())
        .unwrap_or_else(|| home_dir().join(".local/xcbuild-sdk"));
    Args {
        xip,
        output,
        platforms,
        specs,
        devdir,
        assemble_only,
    }
}

/// Run `assemble-devdir.sh` to build the shim DEVELOPER_DIR from the
/// extracted SDK. The script ships next to the binaries in an install
/// (`<prefix>/share/xcbuild/tools/toolchain-shim/`) and in the source tree
/// (`tools/toolchain-shim/`); the shim binary is located the same way.
fn assemble_devdir(sdk: &Path, devdir: &Path) -> Result<(), String> {
    let exe = env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let exe_dir = exe.parent().ok_or("cannot find executable directory")?.to_path_buf();

    let script = if let Some(path) = env::var_os("XCBUILD_ASSEMBLE_SCRIPT") {
        PathBuf::from(path)
    } else {
        let candidates = [
            exe_dir.join("../share/xcbuild/tools/toolchain-shim/assemble-devdir.sh"),
            exe_dir.join("../../../toolchain-shim/assemble-devdir.sh"),
        ];
        candidates
            .iter()
            .map(|path| path.to_path_buf())
            .find(|path| path.exists())
            .ok_or("assemble-devdir.sh not found (set XCBUILD_ASSEMBLE_SCRIPT)")?
    };

    // <base>/tools/toolchain-shim/assemble-devdir.sh: <base> is the share
    // directory for an install, the repository root for a source build.
    let base = script
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .ok_or("unexpected assemble-devdir.sh location")?
        .to_path_buf();

    let shim = if let Some(path) = env::var_os("XCBUILD_SHIM_BIN") {
        PathBuf::from(path)
    } else {
        let candidates = [
            exe_dir.join("shim/toolchain-shim"),
            exe_dir.join("../bin/shim/toolchain-shim"),
            exe_dir.join("../../../toolchain-shim/target/release/toolchain-shim"),
        ];
        candidates
            .iter()
            .map(|path| path.to_path_buf())
            .find(|path| path.exists())
            .ok_or("toolchain shim not found (build it or set XCBUILD_SHIM_BIN)")?
    };

    // xcbuild's own launchers (used by script phases that call xcodebuild).
    let xcbuild_bin = [exe_dir.join("xcbuild"), exe_dir.join("../../build/xcbuild")]
        .iter()
        .map(|path| path.to_path_buf())
        .find(|path| path.exists())
        .map(|path| path.parent().map(Path::to_path_buf).unwrap_or_default())
        .unwrap_or_default();

    let mut command = std::process::Command::new("bash");
    command.arg(&script).arg(sdk).arg(devdir).arg(&base).arg(&shim);
    if xcbuild_bin.is_dir() {
        command.arg(&xcbuild_bin);
    }
    let status = command
        .status()
        .map_err(|e| format!("run {}: {e}", script.display()))?;
    if !status.success() {
        return Err(format!("assemble-devdir.sh failed ({status})"));
    }
    Ok(())
}

/// Remember the assembled developer dir as the user's default developer
/// root (`~/.xcsdk/xcode_select_link`), which `xcbuild`/`xcrun` consult
/// when `DEVELOPER_DIR` is not set.
fn remember_devdir(devdir: &Path) -> Result<PathBuf, String> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".to_string())?;
    let dir = home.join(".xcsdk");
    fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let link = dir.join("xcode_select_link");
    let target = if devdir.is_absolute() {
        devdir.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|e| format!("current_dir: {e}"))?
            .join(devdir)
    };
    let target = fs::canonicalize(&target).unwrap_or(target);
    if let Ok(metadata) = fs::symlink_metadata(&link) {
        if metadata.file_type().is_dir() {
            return Err(format!("{} is a directory; expected a file or symlink", link.display()));
        }
        fs::remove_file(&link).map_err(|e| format!("remove {}: {e}", link.display()))?;
    }
    std::os::unix::fs::symlink(&target, &link)
        .map_err(|e| format!("symlink {} -> {}: {e}", link.display(), target.display()))?;
    Ok(link)
}

fn select_devdir(devdir: &Path) {
    match remember_devdir(devdir) {
        Ok(link) => println!(
            "sdk-extract: selected developer dir: {} -> {}",
            link.display(),
            devdir.display()
        ),
        Err(e) => eprintln!(
            "sdk-extract: warning: could not select developer dir ({e}); export DEVELOPER_DIR={}",
            devdir.display()
        ),
    }
}

fn main() {
    let args = parse_args();

    if args.assemble_only {
        let devdir = args
            .devdir
            .clone()
            .unwrap_or_else(|| home_dir().join(".local/xcbuild-devdir"));
        eprintln!(
            "sdk-extract: assembling developer dir at {} from {} ...",
            devdir.display(),
            args.output.display()
        );
        if let Err(e) = assemble_devdir(&args.output, &devdir) {
            fail(e);
        }
        select_devdir(&devdir);
        println!("sdk-extract: developer dir ready: {}", devdir.display());
        println!("export DEVELOPER_DIR={}", devdir.display());
        return;
    }

    eprintln!("sdk-extract: parsing xar TOC of {}", args.xip.display());
    let content = parse_xar_content_entry(&args.xip).unwrap_or_else(|e| fail(e));
    eprintln!(
        "  Content entry: offset={} length={}",
        content.offset, content.length
    );

    // The decompressed payload is ~10 GB: keep it next to the output
    // directory (real disk) instead of /tmp, which may be a small tmpfs.
    let parent = args
        .output
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    fs::create_dir_all(&parent).unwrap_or_else(|e| fail(e));
    let tmp_payload = parent.join(format!(".sdk-extract-payload-{}.cpio", std::process::id()));
    let cleanup = |ok: bool| {
        if !ok {
            let _ = fs::remove_file(&tmp_payload);
        }
    };

    eprintln!("sdk-extract: decoding pbzx -> {}", tmp_payload.display());
    if let Err(e) = decode_pbzx(&args.xip, &content, &tmp_payload) {
        cleanup(false);
        fail(e);
    }

    eprintln!("sdk-extract: indexing cpio archive ...");
    let (entries, carrier_of) = match index_cpio(&tmp_payload) {
        Ok(v) => v,
        Err(e) => {
            cleanup(false);
            fail(e);
        }
    };
    eprintln!("  {} entries, {} unique inodes", entries.len(), carrier_of.len());

    fs::create_dir_all(&args.output).unwrap_or_else(|e| fail(e));
    let mut payload = File::open(&tmp_payload).unwrap_or_else(|e| fail(e));

    let mut materialized: HashMap<(u32, u32), PathBuf> = HashMap::new();
    let (mut files, mut links, mut hardlinks, mut dirs) = (0u32, 0u32, 0u32, 0u32);
    let mut bytes_written: u64 = 0;
    let mut next_progress: u64 = 1 << 30; // every GiB

    for (idx, ent) in entries.iter().enumerate() {
        if ent.name.ends_with("TRAILER!!!") {
            break;
        }
        let Some(rel) = map_output(&ent.name, &args.platforms) else {
            continue;
        };
        let out_path = args.output.join(&rel);
        let ftype = ent.mode & 0o170000;
        if ftype == 0o040000 {
            // directory
            fs::create_dir_all(&out_path).unwrap_or_else(|e| fail(format!("mkdir {}: {e}", out_path.display())));
            dirs += 1;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| fail(e));
        }
        // Carrier entry carries the real data for this inode.
        let carrier = &entries[carrier_of[&(ent.dev, ent.ino)]];
        if ftype == 0o120000 {
            // symlink: data block is the target text
            payload.seek(SeekFrom::Start(carrier.data_offset)).unwrap_or_else(|e| fail(e));
            let mut target = vec![0u8; carrier.size as usize];
            payload.read_exact(&mut target).unwrap_or_else(|e| fail(e));
            let _ = fs::remove_file(&out_path);
            platform::make_symlink(&String::from_utf8_lossy(&target), &out_path)
                .unwrap_or_else(|e| fail(format!("symlink {}: {e}", out_path.display())));
            links += 1;
            continue;
        }
        if ftype != 0o100000 {
            continue; // fifos/devices/etc: skip
        }
        let key = (ent.dev, ent.ino);
        if ent.nlink > 1 {
            if let Some(first) = materialized.get(&key) {
                let _ = fs::remove_file(&out_path);
                match fs::hard_link(first, &out_path) {
                    Ok(()) => {
                        hardlinks += 1;
                        continue;
                    }
                    Err(_) => { /* fall through to copy */ }
                }
            }
        }
        payload.seek(SeekFrom::Start(carrier.data_offset)).unwrap_or_else(|e| fail(e));
        let mut rest = Read::by_ref(&mut payload).take(carrier.size);
        let mut dst = File::create(&out_path)
            .unwrap_or_else(|e| fail(format!("create {}: {e}", out_path.display())));
        let copied = io::copy(&mut rest, &mut dst).unwrap_or_else(|e| fail(e));
        drop(dst);
        platform::set_file_mode(&out_path, ent.mode & 0o7777);
        if ent.nlink > 1 {
            materialized.insert(key, out_path.clone());
        }
        files += 1;
        bytes_written += copied;
        if bytes_written >= next_progress {
            eprintln!("  extracted {:.1} GiB ({} files) ...", bytes_written as f64 / (1u64 << 30) as f64, files);
            next_progress += 1 << 30;
        }
        if idx % 40000 == 0 && idx > 0 {
            eprintln!("  extracted up to entry {idx} ...");
        }
    }
    drop(payload);
    cleanup(false);

    if let Some(specs_src) = &args.specs {
        let dst = args.output.join("Library/Xcode/Specifications");
        match copy_specs(specs_src, &dst) {
            Ok(n) => eprintln!("sdk-extract: copied {n} spec files -> {}", dst.display()),
            Err(e) => fail(e),
        }
    }

    println!(
        "sdk-extract: done. files={files} hardlinks={hardlinks} symlinks={links} dirs={dirs} -> {}",
        args.output.display()
    );

    match args.devdir {
        Some(devdir) => {
            eprintln!("sdk-extract: assembling developer dir at {} ...", devdir.display());
            if let Err(e) = assemble_devdir(&args.output, &devdir) {
                fail(e);
            }
            select_devdir(&devdir);
            println!("sdk-extract: developer dir ready: {}", devdir.display());
            println!("export DEVELOPER_DIR={}", devdir.display());
        }
        None => {
            eprintln!(
                "Next: sdk-extract {} --devdir   (extract + assemble in one step)",
                args.xip.display()
            );
        }
    }
}
