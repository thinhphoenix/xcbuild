---
title: CLI reference
---

# CLI reference

## xcbuild (xcodebuild-compatible)

```sh
xcbuild [action] [options] [KEY=VALUE ...]
```

- `KEY=VALUE` pairs override build settings with the highest precedence.
- `-project <path>` or `-workspace <path>`, plus `-scheme`, `-target` or
  `-alltargets`, select what to build.
- `-configuration <name>`, `-sdk <sdk>`, `-arch <arch>`, `-xcconfig <path>`
  and `-destination <spec>` set the build context.
- `-derivedDataPath <dir>` and `-archivePath <dir>` change output locations.
- `-json` makes the query actions print JSON.
- `-quiet`, `-verbose`, `-dryrun`, `-hideShellScriptEnvironment` affect the
  log.

Actions: `build` (default), `clean`, `archive` are implemented. `install`,
`test` and `analyze` are accepted by the parser but not implemented on Linux
(there is no device or simulator support).

Executors and formatters:

- `-executor ninja|simple` — Ninja is the default (writes `build.ninja`
  and runs Ninja); `simple` is the in-process executor.
- `-formatter <name>` — build log style.
- `-generate` — only generate the Ninja files (used internally by Ninja's
  regenerate rule).

Query actions (all xcodebuild-compatible):

```sh
xcbuild -showsdks
xcbuild -showdestinations
xcbuild -list [-json]
xcbuild -showBuildSettings [-json]
xcbuild -find <tool> [-sdk <sdk>]
xcbuild -version
```

Export:

```sh
xcbuild -exportArchive -archivePath <archive> -exportPath <dir> \
  -exportOptionsPlist ExportOptions.plist
```

License and help: `-help`, `-usage`, `-license`.

## xcrun

Finds SDK and toolchain tools and runs them:

```sh
xcrun --show-sdk-path --sdk iphoneos
xcrun --show-sdk-version --sdk iphoneos
xcrun -find clang
xcrun --sdk iphoneos clang -c file.m -o file.o
```

It resolves through `DEVELOPER_DIR` (or the configured developer root), the
selected SDK and toolchain, then `PATH`.

## codesign

The Rust reimplementation accepts the usual options:

```sh
codesign -f -s - App.app            # ad-hoc sign (deep by default)
codesign -s "Apple Development" -f --keychain cert.p12 App.app
codesign --verify --deep --strict App.app
codesign -d --entitlements :- App.app
```

It signs thin 64-bit Mach-O binaries, generates `_CodeSignature/CodeResources`,
embeds entitlements and supports CMS signatures with a `.p12` certificate.

## Environment variables

| Variable | Effect |
|---|---|
| `DEVELOPER_DIR` | Developer root (SDK + toolchain shim); required for builds |
| `XCBUILD_CODESIGN_P12`, `XCBUILD_CODESIGN_P12_PASSWORD` | Signing certificate and password |
| `XCBUILD_CODESIGN_IDENTITY` | Identity name (default `-`, ad-hoc) |
| `XCBUILD_PROVISIONING_PROFILE` | Provisioning profile for export |
| `XCBUILD_ACTOOL_PLACEHOLDER`, `XCBUILD_IBTOOL_PLACEHOLDER`, `XCBUILD_CODESIGN_PLACEHOLDER` | `1` enables the loud placeholder/no-op modes |
| `XCBUILD_NINJA_JOBS` | Cap Ninja parallelism (`-j N`), e.g. `2` on a small WSL VM |
| `XCBUILD_CCACHE` | `0` disables the ccache wrapper |
| `XCBUILD_INCREMENTAL`, `XCBUILD_INCREMENTAL_DEBUG` | SimpleExecutor incremental control |
| `XCBUILD_AUTO_PATCH`, `XCBUILD_APPLY_PATCHES` | Disable / replace the automatic compatibility-patch step |
| `XCBUILD_SWIFT_WHOLE_MODULE` | `all` builds Swift targets as one module (works around per-file link bugs) |
| `XCBUILD_LD64` | Override the linker binary |
| `XCBUILD_MACRO_PLUGIN_DIR` | Extra directory with Linux macro plugins |
| `XCBUILD_CACHE_DIR` | Cache directory for shim artifacts (defaults to `~/.cache/xcbuild/shim`) |
| `HERMES_CLI_PATH` | Linux `hermesc` used by React Native's bundling script |
