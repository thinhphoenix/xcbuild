/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

/*
 * Minimal SwiftPM ("Package.swift in the working directory") build
 * support for xcodebuild invocations that happen inside a package —
 * most importantly ExpoModulesJSI's build-xcframework.sh, which runs
 * `xcodebuild build -scheme <Pkg>` from the package directory during
 * a CocoaPods script phase. Real xcodebuild synthesizes a scheme
 * from the manifest; we do the equivalent here by driving the Linux
 * `swift package describe/dump-package` tools and building each
 * target directly with the devdir clang/swiftc shims, producing the
 * layout Xcode's SPM build produces:
 *
 *   <SYMROOT>/<Config>-<sdk>/PackageFrameworks/<Product>.framework/
 *   <SYMROOT>/<Config>-<sdk>/<Product>.swiftmodule/
 *   <OBJROOT>/GeneratedModuleMaps-<sdk>/<Target>-Swift.h
 *
 * Scope: manifest parsing via dump-package/describe, target graph
 * from the named product, Swift and Clang targets, dynamic/static
 * library products. External package dependencies, binary targets,
 * plugins, and executable products are rejected loudly.
 */

#include <xcdriver/SPMBuildAction.h>
#include <xcdriver/Action.h>
#include <xcdriver/Options.h>
#include <libutil/Filesystem.h>
#include <libutil/FSUtil.h>
#include <plist/Array.h>
#include <plist/Boolean.h>
#include <plist/Dictionary.h>
#include <plist/Integer.h>
#include <plist/Real.h>
#include <plist/String.h>
#include <plist/Format/Any.h>
#include <plist/Format/JSON.h>
#include <xcsdk/Configuration.h>
#include <xcsdk/Environment.h>
#include <xcsdk/SDK/Manager.h>
#include <xcsdk/SDK/Platform.h>
#include <xcsdk/SDK/Target.h>
#include <pbxsetting/Setting.h>
#include <process/Context.h>
#include <process/User.h>

#include <algorithm>
#include <cstdlib>
#include <functional>
#include <cstdio>
#include <map>
#include <set>
#include <string>
#include <vector>

#if !_WIN32
#include <sys/wait.h>
#endif

using xcdriver::SPMBuildAction;
using xcdriver::Options;
using libutil::Filesystem;
using libutil::FSUtil;

SPMBuildAction::
SPMBuildAction()
{
}

SPMBuildAction::
~SPMBuildAction()
{
}

namespace {

std::string
ShellQuote(std::string const &value)
{
    std::string out = "'";
    for (char c : value) {
        if (c == '\'') {
            out += "'\\''";
        } else {
            out += c;
        }
    }
    out += "'";
    return out;
}

int
RunShell(std::string const &command)
{
    int rc = std::system(command.c_str());
    if (rc == -1) {
        return 1;
    }
#if defined(WEXITSTATUS)
    return WEXITSTATUS(rc);
#else
    return rc;
#endif
}

bool
PathExists(Filesystem const *filesystem, std::string const &path)
{
    return static_cast<bool>(filesystem->type(path));
}

plist::Dictionary const *
AsDict(plist::Object const *object)
{
    return plist::CastTo<plist::Dictionary>(object);
}

std::string
DictString(plist::Dictionary const *dict, std::string const &key)
{
    if (dict == nullptr) {
        return "";
    }
    auto *value = dict->value<plist::String>(key);
    return value != nullptr ? value->value() : "";
}

std::vector<std::string>
DictStringList(plist::Dictionary const *dict, std::string const &key)
{
    std::vector<std::string> result;
    if (dict == nullptr) {
        return result;
    }
    auto *array = dict->value<plist::Array>(key);
    if (array == nullptr) {
        return result;
    }
    for (size_t n = 0; n < array->count(); n++) {
        if (auto *value = array->value<plist::String>(n)) {
            result.push_back(value->value());
        }
    }
    return result;
}

struct SPMTarget {
    std::string name;
    std::string c99name;
    std::string type;       // describe: library / test / binary / ...
    std::string moduleType; // describe: SwiftTarget / ClangTarget / ...
    std::string path;       // relative to package dir (may be empty)
    std::vector<std::string> sources; // relative to path
    std::vector<std::string> dependencies;

    std::vector<std::string> cFlags;
    std::vector<std::string> cxxFlags;
    std::vector<std::string> swiftFlags;
    std::vector<std::string> linkerFlags;
    std::vector<std::string> cHeaderSearchPaths;
    std::vector<std::string> cxxHeaderSearchPaths;
    std::vector<std::string> swiftHeaderSearchPaths;
    std::vector<std::string> cDefines;
    std::vector<std::string> cxxDefines;
    std::vector<std::string> swiftDefines;
    std::vector<std::string> upcomingFeatures;
    std::vector<std::string> experimentalFeatures;
    std::vector<std::string> linkedLibraries;
    std::vector<std::string> linkedFrameworks;
    bool interoperabilityCxx = false;
};

struct BuiltTarget {
    std::string archivePath;
    std::string swiftmoduleDir;
    std::string moduleMapPath;
};

std::string
FindSwiftPackage(Filesystem const *filesystem, process::Context const *processContext, process::User const *user)
{
    if (auto envValue = processContext->environmentVariable("SWIFT_PACKAGE")) {
        if (!envValue->empty() && PathExists(filesystem, *envValue)) {
            return *envValue;
        }
    }
    // PATH lookup.
    if (auto pathEnv = processContext->environmentVariable("PATH")) {
        std::string pathValue = *pathEnv;
        std::string::size_type start = 0;
        while (start <= pathValue.size()) {
            std::string::size_type colon = pathValue.find(':', start);
            std::string dir = pathValue.substr(start, colon == std::string::npos ? std::string::npos : colon - start);
            if (!dir.empty()) {
                std::string candidate = dir + "/swift-package";
                auto type = filesystem->type(candidate);
                if (type && *type == Filesystem::Type::File) {
                    return candidate;
                }
            }
            if (colon == std::string::npos) {
                break;
            }
            start = colon + 1;
        }
    }
    // Known Linux Swift toolchain locations under user homes.
    std::vector<std::string> homes;
    if (auto home = user->userHomeDirectory()) {
        homes.push_back(*home);
    }
    homes.push_back("/home/builder");
    homes.push_back("/root");
    for (std::string const &home : homes) {
        std::vector<std::string> found;
        filesystem->readDirectory(home, false, [&](std::string const &entry) -> bool {
            if (entry.rfind("swift-", 0) == 0) {
                std::string candidate = home + "/" + entry + "/usr/bin/swift-package";
                if (PathExists(filesystem, candidate)) {
                    found.push_back(candidate);
                }
            }
            return true;
        });
        if (!found.empty()) {
            std::sort(found.begin(), found.end());
            return found.back();
        }
    }
    return "";
}

std::string
FindToolchainTool(Filesystem const *filesystem, std::string const &developerRoot, std::string const &tool)
{
    std::string direct = developerRoot + "/Toolchains/XcodeDefault.xctoolchain/usr/bin/" + tool;
    if (PathExists(filesystem, direct)) {
        return direct;
    }
    std::string toolchainsDir = developerRoot + "/Toolchains";
    std::string result;
    filesystem->readDirectory(toolchainsDir, false, [&](std::string const &entry) -> bool {
        std::string candidate = toolchainsDir + "/" + entry + "/usr/bin/" + tool;
        if (PathExists(filesystem, candidate)) {
            result = candidate;
            return false;
        }
        return true;
    });
    if (!result.empty()) {
        return result;
    }
    return tool;
}

std::unique_ptr<plist::Object>
RunSwiftPMJson(Filesystem *filesystem, std::string const &swiftPackage, std::string const &packageDir, std::string const &subcommand, std::string const &outPath)
{
    std::string errPath = outPath + ".err";
    std::string cmd = "cd " + ShellQuote(packageDir) + " && " + ShellQuote(swiftPackage) + " " + subcommand +
        " > " + ShellQuote(outPath) + " 2> " + ShellQuote(errPath);
    fprintf(stderr, "[SPM] running: swift-package %s\n", subcommand.c_str());
    if (RunShell(cmd) != 0) {
        std::vector<uint8_t> errBytes;
        if (filesystem->read(&errBytes, errPath)) {
            fprintf(stderr, "%s", std::string(errBytes.begin(), errBytes.end()).c_str());
        }
        return nullptr;
    }
    std::vector<uint8_t> contents;
    if (!filesystem->read(&contents, outPath)) {
        return nullptr;
    }
    auto parsed = plist::Format::JSON::Deserialize(contents, plist::Format::JSON::Create());
    if (parsed.first == nullptr) {
        fprintf(stderr, "error: failed to parse swift-package output: %s\n", parsed.second.c_str());
        return nullptr;
    }
    return std::move(parsed.first);
}

bool
HasFlag(std::vector<std::string> const &flags, std::string const &flag)
{
    return std::find(flags.begin(), flags.end(), flag) != flags.end();
}

std::vector<std::string>
TokenizeSettingValue(std::string value)
{
    // Split a raw build-setting value into shell-like tokens, honoring
    // quotes and dropping $(inherited).
    std::vector<std::string> tokens;
    std::string current;
    char quote = 0;
    bool haveToken = false;
    for (size_t i = 0; i <= value.size(); i++) {
        char c = i < value.size() ? value[i] : ' ';
        if (quote != 0) {
            if (c == quote) {
                quote = 0;
            } else {
                current += c;
            }
            continue;
        }
        if (c == '\'' || c == '"') {
            quote = c;
            haveToken = true;
            continue;
        }
        if (c == ' ' || c == '\t') {
            if (haveToken) {
                tokens.push_back(current);
                current.clear();
                haveToken = false;
            }
            continue;
        }
        current += c;
        haveToken = true;
    }
    std::vector<std::string> result;
    for (auto const &token : tokens) {
        if (token != "$(inherited)" && token != "${inherited}") {
            result.push_back(token);
        }
    }
    return result;
}

ext::optional<std::string>
CommandLineSetting(Options const &options, std::string const &name)
{
    for (auto const &setting : options.settings()) {
        if (setting.name() == name) {
            return setting.value().raw();
        }
    }
    return ext::nullopt;
}

} // anonymous namespace

bool SPMBuildAction::
IsSPMBuild(Filesystem const *filesystem, Options const &options, process::Context const *processContext)
{
    if (options.workspace() || options.project()) {
        return false;
    }
    std::string const &cwd = processContext->currentDirectory();
    if (!PathExists(filesystem, cwd + "/Package.swift")) {
        return false;
    }
    bool hasProject = false;
    filesystem->readDirectory(cwd, false, [&](std::string const &entry) -> bool {
        std::string ext = FSUtil::GetFileExtension(entry);
        if (ext == "xcodeproj" || ext == "xcworkspace") {
            hasProject = true;
            return false;
        }
        return true;
    });
    return !hasProject;
}

int SPMBuildAction::
Run(process::User const *user, process::Context const *processContext, process::Launcher *processLauncher, Filesystem *filesystem, Options const &options)
{
    (void)processLauncher;
    std::string const &cwd = processContext->currentDirectory();
    std::string packageDir = cwd;

    std::string configuration = options.configuration().value_or("Debug");
    std::string sdkName = options.sdk().value_or("iphoneos");
    std::string arch = options.arch().value_or("arm64");
    {
        std::string::size_type space = arch.find_first_of(" ,\t");
        if (space != std::string::npos) {
            arch = arch.substr(0, space);
        }
    }

    std::string derivedData;
    if (options.derivedDataPath()) {
        derivedData = FSUtil::ResolveRelativePath(*options.derivedDataPath(), cwd);
    } else {
        derivedData = cwd + "/.build";
    }

    /* clean action for SPM builds: wipe the derived data directory. */
    bool wantsBuild = false;
    bool wantsClean = false;
    for (auto const &action : options.actions()) {
        if (action == "clean") {
            wantsClean = true;
        } else {
            wantsBuild = true;
        }
    }
    if (wantsClean) {
        if (filesystem->type(derivedData)) {
            filesystem->removeDirectory(derivedData, true);
        }
        printf("** CLEAN SUCCEEDED **\n");
        if (!wantsBuild) {
            return 0;
        }
    }

    /* Locate swift-package (Linux SwiftPM) and the SDK. */
    std::string swiftPackage = FindSwiftPackage(filesystem, processContext, user);
    if (swiftPackage.empty()) {
        fprintf(stderr, "error: swift-package not found (install a Linux Swift toolchain or set SWIFT_PACKAGE)\n");
        return 1;
    }

    ext::optional<std::string> developerRoot = xcsdk::Environment::DeveloperRoot(user, processContext, filesystem);
    if (!developerRoot) {
        fprintf(stderr, "error: unable to find developer dir (set DEVELOPER_DIR)\n");
        return 1;
    }
    auto sdkConfig = xcsdk::Configuration::Load(filesystem, xcsdk::Configuration::DefaultPaths(user, processContext));
    auto manager = xcsdk::SDK::Manager::Open(filesystem, *developerRoot, sdkConfig);
    if (manager == nullptr) {
        fprintf(stderr, "error: unable to open developer directory '%s'\n", developerRoot->c_str());
        return 1;
    }
    xcsdk::SDK::Target::shared_ptr sdkTarget = manager->findTarget(filesystem, sdkName);
    if (sdkTarget == nullptr) {
        fprintf(stderr, "error: cannot find sdk '%s'\n", sdkName.c_str());
        return 1;
    }
    std::string sdkPath = sdkTarget->path();
    std::string sdkCanonical = sdkTarget->canonicalName().value_or(sdkName);

    std::string swiftcPath = FindToolchainTool(filesystem, *developerRoot, "swiftc");
    std::string clangPath = FindToolchainTool(filesystem, *developerRoot, "clang");
    std::string clangxxPath = FindToolchainTool(filesystem, *developerRoot, "clang++");
    std::string libtoolPath = FindToolchainTool(filesystem, *developerRoot, "libtool");

    /* Parse the package manifest (describe + dump-package). */
    std::string tmpDir = derivedData + "/xcbuild-spm";
    filesystem->createDirectory(tmpDir, true);
    std::unique_ptr<plist::Object> describeRoot = RunSwiftPMJson(filesystem, swiftPackage, packageDir, "describe --type json", tmpDir + "/describe.json");
    std::unique_ptr<plist::Object> dumpRoot = RunSwiftPMJson(filesystem, swiftPackage, packageDir, "dump-package", tmpDir + "/dump.json");
    if (!describeRoot || !dumpRoot) {
        return 1;
    }
    plist::Dictionary const *describe = AsDict(describeRoot.get());
    plist::Dictionary const *dump = AsDict(dumpRoot.get());
    if (describe == nullptr || dump == nullptr) {
        fprintf(stderr, "error: swift-package output is not a JSON object\n");
        return 1;
    }

    /* Platforms from the manifest: deployment targets per OS. */
    std::map<std::string, std::string> platformVersions;
    if (auto *platforms = describe->value<plist::Array>("platforms")) {
        for (size_t n = 0; n < platforms->count(); n++) {
            auto *entry = platforms->value<plist::Dictionary>(n);
            if (entry != nullptr) {
                std::string name = DictString(entry, "name");
                std::string version = DictString(entry, "version");
                if (!name.empty() && !version.empty()) {
                    platformVersions[name] = version;
                }
            }
        }
    }

    // Platform (SDK) -> SwiftPM platform name / triple OS component.
    std::string platformName;
    std::string tripleOS;
    std::string deploymentFlagPrefix;
    bool isSimulator = sdkCanonical.find("simulator") != std::string::npos;
    if (sdkCanonical.rfind("iphoneos", 0) == 0 || sdkCanonical.rfind("iphonesimulator", 0) == 0) {
        platformName = "ios";
        tripleOS = "ios";
        deploymentFlagPrefix = "-mios-version-min=";
    } else if (sdkCanonical.rfind("macosx", 0) == 0) {
        platformName = "macos";
        tripleOS = "macos";
        deploymentFlagPrefix = "-mmacosx-version-min=";
    } else if (sdkCanonical.rfind("appletv", 0) == 0) {
        platformName = "tvos";
        tripleOS = "tvos";
        deploymentFlagPrefix = "-mtvos-version-min=";
    } else if (sdkCanonical.rfind("watch", 0) == 0) {
        platformName = "watchos";
        tripleOS = "watchos";
        deploymentFlagPrefix = "-mwatchos-version-min=";
    } else if (sdkCanonical.rfind("xr", 0) == 0) {
        platformName = "visionos";
        tripleOS = "xros";
        deploymentFlagPrefix = "-mxros-version-min=";
    } else {
        fprintf(stderr, "error: unsupported SDK '%s' for SPM build\n", sdkCanonical.c_str());
        return 1;
    }
    std::string deploymentTarget = platformVersions.count(platformName) ? platformVersions[platformName] : sdkTarget->defaultDeploymentTarget().value_or("12.0");
    std::string triple = arch + "-apple-" + tripleOS + deploymentTarget + (isSimulator ? "-simulator" : "");

    /* Products: pick by -scheme (product name), else first library. */
    struct ProductInfo {
        std::string name;
        std::string type; // dynamic / static / executable / ""
        std::vector<std::string> targets;
    };
    std::vector<ProductInfo> products;
    if (auto *productArray = describe->value<plist::Array>("products")) {
        for (size_t n = 0; n < productArray->count(); n++) {
            auto *entry = productArray->value<plist::Dictionary>(n);
            if (entry == nullptr) {
                continue;
            }
            ProductInfo product;
            product.name = DictString(entry, "name");
            product.targets = DictStringList(entry, "targets");
            if (auto *typeDict = entry->value<plist::Dictionary>("type")) {
                if (auto *library = typeDict->value<plist::Array>("library")) {
                    if (auto *kind = library->value<plist::String>(0)) {
                        product.type = kind->value();
                    }
                }
            }
            products.push_back(product);
        }
    }
    std::string schemeName = options.scheme().value_or("");
    ProductInfo const *product = nullptr;
    for (auto const &candidate : products) {
        if (schemeName.empty() ? (candidate.type == "dynamic" || candidate.type == "static") : candidate.name == schemeName) {
            product = &candidate;
            break;
        }
    }
    if (product == nullptr) {
        fprintf(stderr, "error: no library product matches scheme '%s'\n", schemeName.c_str());
        return 1;
    }
    if (product->type == "executable") {
        fprintf(stderr, "error: SPM executable products are not supported by the xcbuild driver yet\n");
        return 1;
    }
    bool dynamicProduct = product->type == "dynamic";

    /* Targets from describe, settings from dump-package. */
    std::map<std::string, SPMTarget> targets;
    if (auto *targetArray = describe->value<plist::Array>("targets")) {
        for (size_t n = 0; n < targetArray->count(); n++) {
            auto *entry = targetArray->value<plist::Dictionary>(n);
            if (entry == nullptr) {
                continue;
            }
            SPMTarget target;
            target.name = DictString(entry, "name");
            target.c99name = DictString(entry, "c99name");
            if (target.c99name.empty()) {
                target.c99name = target.name;
                std::replace(target.c99name.begin(), target.c99name.end(), '-', '_');
            }
            target.type = DictString(entry, "type");
            target.moduleType = DictString(entry, "module_type");
            target.path = DictString(entry, "path");
            target.sources = DictStringList(entry, "sources");
            if (auto *deps = entry->value<plist::Array>("target_dependencies")) {
                for (size_t d = 0; d < deps->count(); d++) {
                    plist::Object const *depObject = deps->value(d);
                    if (auto *depName = plist::CastTo<plist::String>(depObject)) {
                        target.dependencies.push_back(depName->value());
                    } else if (auto *depDict = plist::CastTo<plist::Dictionary>(depObject)) {
                        if (auto *byName = depDict->value<plist::Array>("byName")) {
                            if (auto *depName = byName->value<plist::String>(0)) {
                                target.dependencies.push_back(depName->value());
                            }
                        }
                    }
                }
            }
            targets[target.name] = target;
        }
    }
    if (auto *targetArray = dump->value<plist::Array>("targets")) {
        for (size_t n = 0; n < targetArray->count(); n++) {
            auto *entry = targetArray->value<plist::Dictionary>(n);
            if (entry == nullptr) {
                continue;
            }
            auto found = targets.find(DictString(entry, "name"));
            if (found == targets.end()) {
                continue;
            }
            SPMTarget &target = found->second;
            std::string targetDir = packageDir + "/" + target.path;
            auto *settings = entry->value<plist::Array>("settings");
            if (settings == nullptr) {
                continue;
            }
            for (size_t s = 0; s < settings->count(); s++) {
                auto *setting = settings->value<plist::Dictionary>(s);
                if (setting == nullptr) {
                    continue;
                }
                std::string tool = DictString(setting, "tool");
                auto *kind = setting->value<plist::Dictionary>("kind");
                if (kind == nullptr) {
                    continue;
                }
                for (size_t k = 0; k < kind->count(); k++) {
                    std::string kindName = kind->key(k);
                    auto *kindValue = kind->value<plist::Dictionary>(k);
                    if (kindValue == nullptr) {
                        continue;
                    }
                    if (kindName == "unsafeFlags") {
                        std::vector<std::string> flags = DictStringList(kindValue, "_0");
                        if (tool == "swift") {
                            target.swiftFlags.insert(target.swiftFlags.end(), flags.begin(), flags.end());
                        } else if (tool == "cxx") {
                            target.cxxFlags.insert(target.cxxFlags.end(), flags.begin(), flags.end());
                        } else if (tool == "c") {
                            target.cFlags.insert(target.cFlags.end(), flags.begin(), flags.end());
                        } else if (tool == "linker") {
                            target.linkerFlags.insert(target.linkerFlags.end(), flags.begin(), flags.end());
                        } else {
                            target.cFlags.insert(target.cFlags.end(), flags.begin(), flags.end());
                            target.cxxFlags.insert(target.cxxFlags.end(), flags.begin(), flags.end());
                            target.swiftFlags.insert(target.swiftFlags.end(), flags.begin(), flags.end());
                            target.linkerFlags.insert(target.linkerFlags.end(), flags.begin(), flags.end());
                        }
                    } else if (kindName == "headerSearchPath") {
                        std::string path = DictString(kindValue, "_0");
                        if (!path.empty()) {
                            std::string resolved = (!path.empty() && path[0] == '/') ? path : targetDir + "/" + path;
                            if (tool == "swift") {
                                target.swiftHeaderSearchPaths.push_back(resolved);
                            } else if (tool == "c") {
                                target.cHeaderSearchPaths.push_back(resolved);
                            } else {
                                target.cxxHeaderSearchPaths.push_back(resolved);
                                if (tool.empty()) {
                                    target.cHeaderSearchPaths.push_back(resolved);
                                    target.swiftHeaderSearchPaths.push_back(resolved);
                                }
                            }
                        }
                    } else if (kindName == "define") {
                        std::string define = DictString(kindValue, "_0");
                        std::string value = DictString(kindValue, "_1");
                        if (!define.empty()) {
                            std::string flag = "-D" + define + (value.empty() ? "" : "=" + value);
                            if (tool == "swift") {
                                target.swiftDefines.push_back(flag);
                            } else if (tool == "c") {
                                target.cDefines.push_back(flag);
                            } else {
                                target.cxxDefines.push_back(flag);
                            }
                        }
                    } else if (kindName == "interoperabilityMode") {
                        if (tool == "swift" && DictString(kindValue, "_0") == "Cxx") {
                            target.interoperabilityCxx = true;
                        }
                    } else if (kindName == "enableUpcomingFeature") {
                        std::string feature = DictString(kindValue, "_0");
                        if (!feature.empty()) {
                            target.upcomingFeatures.push_back(feature);
                        }
                    } else if (kindName == "enableExperimentalFeature") {
                        std::string feature = DictString(kindValue, "_0");
                        if (!feature.empty()) {
                            target.experimentalFeatures.push_back(feature);
                        }
                    } else if (kindName == "linkedLibrary") {
                        target.linkedLibraries.push_back(DictString(kindValue, "_0"));
                    } else if (kindName == "linkedFramework") {
                        target.linkedFrameworks.push_back(DictString(kindValue, "_0"));
                    }
                }
            }
        }
    }
    if (targets.empty()) {
        fprintf(stderr, "error: package has no targets\n");
        return 1;
    }

    std::string cxxLanguageStandard = DictString(dump, "cxxLanguageStandard");
    if (cxxLanguageStandard.empty()) {
        cxxLanguageStandard = DictString(describe, "cxx_language_standard");
    }
    std::string cLanguageStandard = DictString(dump, "cLanguageStandard");
    std::vector<std::string> swiftLanguageVersions = DictStringList(describe, "swift_languages_versions");
    if (swiftLanguageVersions.empty()) {
        swiftLanguageVersions = DictStringList(dump, "swiftLanguageVersions");
    }

    /* Output locations (mirroring Xcode's SPM build layout). */
    std::string symroot = CommandLineSetting(options, "SYMROOT").value_or(derivedData + "/Build/Products");
    std::string objroot = CommandLineSetting(options, "OBJROOT").value_or(derivedData + "/Build/Intermediates.noindex");
    if (!symroot.empty() && symroot[0] != '/') {
        symroot = FSUtil::ResolveRelativePath(symroot, cwd);
    }
    if (!objroot.empty() && objroot[0] != '/') {
        objroot = FSUtil::ResolveRelativePath(objroot, cwd);
    }
    // SDK short name without version suffix (iphoneos27.3 -> iphoneos),
    // as used in Xcode's build-products directory names.
    std::string sdkShort = sdkCanonical;
    while (!sdkShort.empty() && (isdigit((unsigned char)sdkShort.back()) || sdkShort.back() == '.')) {
        sdkShort.pop_back();
    }
    std::string buildDirName = (sdkShort == "macosx") ? configuration : configuration + "-" + sdkShort;
    std::string productsDir = symroot + "/" + buildDirName;
    std::string generatedMapsDir = objroot + "/" + ((sdkShort == "macosx") ? "GeneratedModuleMaps" : "GeneratedModuleMaps-" + sdkShort);
    filesystem->createDirectory(productsDir, true);
    filesystem->createDirectory(generatedMapsDir, true);

    std::string otherLdflags;
    if (auto value = CommandLineSetting(options, "OTHER_LDFLAGS")) {
        std::vector<std::string> tokens = TokenizeSettingValue(*value);
        for (size_t n = 0; n < tokens.size(); n++) {
            otherLdflags += (n ? " " : "") + ShellQuote(tokens[n]);
        }
    }
    bool wholeModule = CommandLineSetting(options, "SWIFT_COMPILATION_MODE").value_or("") == "wholemodule";
    bool dwarfFormat = CommandLineSetting(options, "DEBUG_INFORMATION_FORMAT").value_or("").find("dwarf") != std::string::npos;

    std::map<std::string, BuiltTarget> built;
    std::set<std::string> visiting;
    // Module maps referenced from Swift target flags (e.g. Expo's generated
    // `jsi` map via unsafeFlags). Consumers of the framework need these
    // registered to import the Swift module, so they are shipped inside the
    // framework's Headers directory during assembly below.
    std::vector<std::string> externalModuleMaps;

    auto runLogged = [&](std::string const &label, std::string const &cmd) -> bool {
        std::string logPath = tmpDir + "/" + label + ".log";
        std::string full = cmd + " > " + ShellQuote(logPath) + " 2>&1";
        fprintf(stderr, "[SPM] %s\n", label.c_str());
        if (RunShell(full) != 0) {
            std::vector<uint8_t> bytes;
            if (filesystem->read(&bytes, logPath)) {
                std::string text(bytes.begin(), bytes.end());
                std::string::size_type tail = text.size() > 6000 ? text.size() - 6000 : 0;
                fprintf(stderr, "%s", text.substr(tail).c_str());
            }
            return false;
        }
        return true;
    };

    std::function<bool(std::string const &, bool)> buildTarget = [&](std::string const &name, bool isMain) -> bool {
        if (built.count(name)) {
            return true;
        }
        auto found = targets.find(name);
        if (found == targets.end()) {
            fprintf(stderr, "error: SPM dependency target '%s' is not in this package (external package dependencies are not supported)\n", name.c_str());
            return false;
        }
        if (!visiting.insert(name).second) {
            fprintf(stderr, "error: SPM dependency cycle at '%s'\n", name.c_str());
            return false;
        }
        SPMTarget &target = found->second;
        std::string targetDir = packageDir + "/" + target.path;

        std::vector<std::string> depArchives;
        std::vector<std::string> depSwiftmoduleDirs;
        std::vector<std::string> depModuleMaps;
        for (auto const &dep : target.dependencies) {
            if (targets.count(dep) == 0) {
                fprintf(stderr, "error: SPM dependency '%s' of '%s' is not a target in this package (external packages unsupported)\n", dep.c_str(), name.c_str());
                return false;
            }
            if (!buildTarget(dep, false)) {
                return false;
            }
            if (!built[dep].archivePath.empty()) {
                depArchives.push_back(built[dep].archivePath);
            }
            if (!built[dep].swiftmoduleDir.empty()) {
                depSwiftmoduleDirs.push_back(built[dep].swiftmoduleDir);
            }
            if (!built[dep].moduleMapPath.empty()) {
                depModuleMaps.push_back(built[dep].moduleMapPath);
            }
        }

        if (target.type == "binary") {
            fprintf(stderr, "error: SPM binary targets are not supported (target '%s')\n", name.c_str());
            return false;
        }

        bool isSwift = target.moduleType == "SwiftTarget";
        bool isClang = target.moduleType == "ClangTarget";
        std::string objectsDir = objroot + "/" + name + "/Objects-normal/" + arch;
        filesystem->createDirectory(objectsDir, true);

        if (isClang) {
            // SwiftPM implicitly adds the target's include/ directory
            // to the header search path for C-family targets.
            std::string implicitInclude = targetDir + "/include";
            if (PathExists(filesystem, implicitInclude) &&
                std::find(target.cxxHeaderSearchPaths.begin(), target.cxxHeaderSearchPaths.end(), implicitInclude) == target.cxxHeaderSearchPaths.end()) {
                target.cxxHeaderSearchPaths.push_back(implicitInclude);
            }
            if (PathExists(filesystem, implicitInclude) &&
                std::find(target.cHeaderSearchPaths.begin(), target.cHeaderSearchPaths.end(), implicitInclude) == target.cHeaderSearchPaths.end()) {
                target.cHeaderSearchPaths.push_back(implicitInclude);
            }
            std::vector<std::string> objects;
            size_t index = 0;
            for (auto const &source : target.sources) {
                std::string sourcePath = targetDir + "/" + source;
                std::string ext = FSUtil::GetFileExtension(sourcePath);
                std::string lower = ext;
                std::transform(lower.begin(), lower.end(), lower.begin(), ::tolower);
                bool isCxx = (lower == "cpp" || lower == "cxx" || lower == "cc" || lower == "c++" || lower == "mm");
                std::string compiler = isCxx ? clangxxPath : clangPath;
                std::string objectPath = objectsDir + "/" + std::to_string(index++) + ".o";
                std::string cmd = ShellQuote(compiler) + " -arch " + ShellQuote(arch) +
                    " -isysroot " + ShellQuote(sdkPath) +
                    " " + deploymentFlagPrefix + ShellQuote(deploymentTarget);
                if (isCxx) {
                    if (!cxxLanguageStandard.empty()) {
                        cmd += " -std=" + cxxLanguageStandard;
                    }
                    for (auto const &inc : target.cxxHeaderSearchPaths) {
                        cmd += " -I" + ShellQuote(inc);
                    }
                    for (auto const &def : target.cxxDefines) {
                        cmd += " " + ShellQuote(def);
                    }
                    for (auto const &flag : target.cxxFlags) {
                        cmd += " " + ShellQuote(flag);
                    }
                    if (lower == "mm") {
                        cmd += " -x objective-c++";
                    }
                } else {
                    if (!cLanguageStandard.empty()) {
                        cmd += " -std=" + cLanguageStandard;
                    }
                    for (auto const &inc : target.cHeaderSearchPaths) {
                        cmd += " -I" + ShellQuote(inc);
                    }
                    for (auto const &def : target.cDefines) {
                        cmd += " " + ShellQuote(def);
                    }
                    for (auto const &flag : target.cFlags) {
                        cmd += " " + ShellQuote(flag);
                    }
                    if (lower == "m") {
                        cmd += " -x objective-c";
                    }
                }
                for (auto const &moduleMap : depModuleMaps) {
                    cmd += " -fmodule-map-file=" + ShellQuote(moduleMap);
                }
                cmd += " -c " + ShellQuote(sourcePath) + " -o " + ShellQuote(objectPath);
                if (!runLogged("clang-" + name + "-" + std::to_string(index), cmd)) {
                    return false;
                }
                objects.push_back(objectPath);
            }
            std::string archivePath = objroot + "/" + name + "/lib" + name + ".a";
            filesystem->createDirectory(objroot + "/" + name, true);
            std::string cmd = ShellQuote(libtoolPath) + " -static -arch_only " + ShellQuote(arch) + " -o " + ShellQuote(archivePath);
            for (auto const &object : objects) {
                cmd += " " + ShellQuote(object);
            }
            if (!runLogged("libtool-" + name, cmd)) {
                return false;
            }
            // Generate a module map for this Clang target (as SwiftPM
            // does in GeneratedModuleMaps) listing the headers under
            // its include/ directory, so dependents can import it.
            std::string moduleMapPath;
            {
                std::string includeDir = targetDir + "/include";
                std::vector<std::string> headers;
                std::vector<std::string> stack{ includeDir };
                while (!stack.empty()) {
                    std::string dir = stack.back();
                    stack.pop_back();
                    filesystem->readDirectory(dir, false, [&](std::string const &entry) -> bool {
                        std::string path = dir + "/" + entry;
                        auto type = filesystem->type(path);
                        if (type && *type == Filesystem::Type::Directory) {
                            stack.push_back(path);
                        } else {
                            std::string ext = FSUtil::GetFileExtension(path);
                            std::transform(ext.begin(), ext.end(), ext.begin(), ::tolower);
                            if (ext == "h" || ext == "hh" || ext == "hpp" || ext == "hxx") {
                                headers.push_back(path);
                            }
                        }
                        return true;
                    });
                }
                if (!headers.empty()) {
                    std::sort(headers.begin(), headers.end());
                    bool hasCxxSources = false;
                    for (auto const &source : target.sources) {
                        std::string ext = FSUtil::GetFileExtension(source);
                        std::transform(ext.begin(), ext.end(), ext.begin(), ::tolower);
                        if (ext == "cpp" || ext == "cxx" || ext == "cc" || ext == "mm") {
                            hasCxxSources = true;
                        }
                    }
                    std::string modulemap = "module " + target.c99name + " {\n";
                    if (hasCxxSources) {
                        modulemap += "  requires cplusplus\n";
                    }
                    for (auto const &header : headers) {
                        modulemap += "  header \"" + header + "\"\n";
                    }
                    modulemap += "  export *\n";
                    modulemap += "}\n";
                    moduleMapPath = generatedMapsDir + "/" + target.c99name + ".modulemap";
                    std::vector<uint8_t> bytes(modulemap.begin(), modulemap.end());
                    filesystem->write(bytes, moduleMapPath);
                }
            }
            built[name] = BuiltTarget{ archivePath, "", moduleMapPath };
            return true;
        }

        if (isSwift) {
            if (!isMain) {
                fprintf(stderr, "error: SPM product has multiple Swift targets; only the product's main Swift target is supported (target '%s')\n", name.c_str());
                return false;
            }
            if (!dynamicProduct) {
                fprintf(stderr, "error: SPM static library products with a Swift main target are not supported yet (target '%s')\n", name.c_str());
                return false;
            }
            // Swift 6 lays swiftmodule outputs out flat as
            // <name>.swiftmodule/<triple>.swiftmodule (per-triple files
            // directly under the bundle directory, not a <triple>/
            // subdirectory); the importer only finds that layout.
            std::string tripleDirName = arch + "-apple-" + tripleOS + (isSimulator ? "-simulator" : "");
            std::string swiftmoduleBundleDir = productsDir + "/" + name + ".swiftmodule";
            filesystem->createDirectory(swiftmoduleBundleDir, true);
            std::string generatedHeader = generatedMapsDir + "/" + name + "-Swift.h";

            std::string cmd = ShellQuote(swiftcPath) +
                " -module-name " + ShellQuote(name) +
                " -sdk " + ShellQuote(sdkPath) +
                " -target " + ShellQuote(triple) +
                " -parse-as-library" +
                " -emit-module" +
                " -emit-module-path " + ShellQuote(swiftmoduleBundleDir + "/" + tripleDirName + ".swiftmodule") +
                " -emit-objc-header-path " + ShellQuote(generatedHeader);
            if (HasFlag(target.swiftFlags, "-emit-module-interface")) {
                cmd += " -emit-module-interface-path " + ShellQuote(swiftmoduleBundleDir + "/" + tripleDirName + ".swiftinterface");
            }
            if (!swiftLanguageVersions.empty()) {
                cmd += " -language-mode " + ShellQuote(swiftLanguageVersions.front());
            }
            if (target.interoperabilityCxx && !HasFlag(target.swiftFlags, "-enable-experimental-cxx-interop") && !HasFlag(target.swiftFlags, "-cxx-interoperability-mode=default")) {
                cmd += " -cxx-interoperability-mode=default";
            }
            for (auto const &feature : target.upcomingFeatures) {
                cmd += " -enable-upcoming-feature " + ShellQuote(feature);
            }
            for (auto const &feature : target.experimentalFeatures) {
                cmd += " -enable-experimental-feature " + ShellQuote(feature);
            }
            cmd += (configuration == "Debug" ? " -Onone" : " -O");
            if (dwarfFormat || configuration != "Debug") {
                cmd += " -g";
            }
            if (wholeModule) {
                cmd += " -whole-module-optimization";
            }
            for (auto const &inc : target.swiftHeaderSearchPaths) {
                cmd += " -Xcc -I" + ShellQuote(inc);
            }
            for (auto const &def : target.swiftDefines) {
                cmd += " " + ShellQuote(def);
            }
            for (auto const &flag : target.swiftFlags) {
                cmd += " " + ShellQuote(flag);
                std::string const prefix = "-fmodule-map-file=";
                if (flag.compare(0, prefix.size(), prefix) == 0) {
                    externalModuleMaps.push_back(flag.substr(prefix.size()));
                }
            }
            for (auto const &dir : depSwiftmoduleDirs) {
                cmd += " -I " + ShellQuote(dir);
            }
            for (auto const &moduleMap : depModuleMaps) {
                cmd += " -Xcc -fmodule-map-file=" + ShellQuote(moduleMap);
            }

            std::string frameworkBinary;
            if (isMain && dynamicProduct) {
                std::string frameworkDir = productsDir + "/PackageFrameworks/" + product->name + ".framework";
                filesystem->createDirectory(frameworkDir, true);
                frameworkBinary = frameworkDir + "/" + product->name;
                cmd += " -emit-library -o " + ShellQuote(frameworkBinary) +
                    " -Xlinker -install_name -Xlinker " + ShellQuote("@rpath/" + product->name + ".framework/" + product->name);
            } else {
                cmd += " -c";
            }

            for (auto const &source : target.sources) {
                cmd += " " + ShellQuote(targetDir + "/" + source);
            }
            for (auto const &archive : depArchives) {
                cmd += " " + ShellQuote(archive);
            }
            if (isMain && dynamicProduct) {
                for (auto const &flag : target.linkerFlags) {
                    cmd += " " + ShellQuote(flag);
                }
                for (auto const &lib : target.linkedLibraries) {
                    if (!lib.empty()) {
                        cmd += " -l" + ShellQuote(lib);
                    }
                }
                for (auto const &framework : target.linkedFrameworks) {
                    if (!framework.empty()) {
                        cmd += " -framework " + ShellQuote(framework);
                    }
                }
                if (!otherLdflags.empty()) {
                    cmd += " " + otherLdflags;
                }
            }

            // swiftc locates clang for its final link via PATH; put
            // the toolchain bin first so the shim clang (and thus
            // ld64.lld) is used instead of the host GNU linker.
            std::string moduleCacheDir = objroot + "/ModuleCache/" + name;
            cmd += " -module-cache-path " + ShellQuote(moduleCacheDir);
            cmd = "PATH=" + ShellQuote(FSUtil::GetDirectoryName(swiftcPath)) + ":$PATH " + cmd;
            if (!runLogged("swift-" + name, cmd)) {
                // Swift rejects public extensions on C++ types under
                // library evolution when the types come through the
                // synthesized __ObjC module (Linux importer). Real
                // Xcode/SPM builds accept this package, so retry once
                // without -enable-library-evolution (loses the
                // .swiftinterface, binary module still works).
                std::vector<uint8_t> logBytes;
                std::string logText;
                if (filesystem->read(&logBytes, tmpDir + "/swift-" + name + ".log")) {
                    logText.assign(logBytes.begin(), logBytes.end());
                }
                std::string libEvoToken = "'-enable-library-evolution'";
                if (logText.find("do not support library evolution") != std::string::npos &&
                    cmd.find(libEvoToken) != std::string::npos) {
                    fprintf(stderr, "[SPM] retrying Swift target '%s' without -enable-library-evolution and upcoming/experimental features (C++ interop limitation)\n", name.c_str());
                    std::string retryCmd = cmd;
                    std::string::size_type at = retryCmd.find(libEvoToken);
                    retryCmd.erase(at, libEvoToken.size());
                    // Also drop -enable-upcoming-feature/-enable-experimental-feature
                    // pairs: the resulting module otherwise fails to import
                    // in consumers that do not enable the same features
                    // ("no such module" from the Linux importer). These
                    // flags are emitted unquoted with a quoted value, unlike
                    // unsafeFlags which are fully quoted.
                    for (std::string const flag : { "-enable-upcoming-feature", "-enable-experimental-feature" }) {
                        std::string::size_type pos = retryCmd.find(flag);
                        while (pos != std::string::npos) {
                            std::string::size_type end = pos + flag.size();
                            if (end < retryCmd.size() && retryCmd[end] == ' ') {
                                std::string::size_type valueBegin = end + 1;
                                if (valueBegin < retryCmd.size() && retryCmd[valueBegin] == '\'') {
                                    std::string::size_type valueEnd = retryCmd.find('\'', valueBegin + 1);
                                    if (valueEnd != std::string::npos) {
                                        end = valueEnd + 1;
                                    }
                                }
                            }
                            std::string::size_type begin = (pos > 0 && retryCmd[pos - 1] == ' ') ? pos - 1 : pos;
                            retryCmd.erase(begin, end - begin);
                            pos = retryCmd.find(flag, begin);
                        }
                    }
                    std::string retryCache = moduleCacheDir + "-nolibevo";
                    std::string::size_type cacheAt = retryCmd.find(moduleCacheDir);
                    if (cacheAt != std::string::npos) {
                        retryCmd.replace(cacheAt, moduleCacheDir.size(), retryCache);
                    }
                    if (!runLogged("swift-" + name + "-nolibevo", retryCmd)) {
                        return false;
                    }
                } else {
                    return false;
                }
            }

            built[name] = BuiltTarget{ "", swiftmoduleBundleDir, "" };
            return true;
        }

        fprintf(stderr, "error: unsupported SPM target type '%s' for target '%s'\n", target.moduleType.c_str(), name.c_str());
        return false;
    };

    for (auto const &targetName : product->targets) {
        bool isMain = (targetName == product->name) || (product->targets.size() == 1);
        if (!buildTarget(targetName, isMain)) {
            return 1;
        }
    }

    /* Assemble the framework bundle for dynamic library products. */
    if (dynamicProduct) {
        std::string frameworkDir = productsDir + "/PackageFrameworks/" + product->name + ".framework";
        filesystem->createDirectory(frameworkDir, true);
        auto info = plist::Dictionary::New();
        info->set("CFBundleExecutable", plist::String::New(product->name));
        info->set("CFBundleName", plist::String::New(product->name));
        info->set("CFBundleIdentifier", plist::String::New("org.swiftpm." + product->name));
        info->set("CFBundlePackageType", plist::String::New("FMWK"));
        info->set("CFBundleShortVersionString", plist::String::New("1.0"));
        info->set("CFBundleVersion", plist::String::New("1"));
        auto serialized = plist::Format::Any::Serialize(info.get(), plist::Format::Any::Create(plist::Format::XML::Create(plist::Format::Encoding::UTF8)));
        if (serialized.first != nullptr) {
            filesystem->write(*serialized.first, frameworkDir + "/Info.plist");
        }
        // Ship module maps inside Headers/ so downstream consumers can
        // register them when importing the Swift module: the Swift module
        // records Clang dependencies (e.g. the C++ target as
        // <Product>_Cxx, plus externally referenced maps such as Expo's
        // generated `jsi` map) that are not discoverable from the
        // framework alone otherwise.
        {
            std::string headersDir = frameworkDir + "/Headers";
            filesystem->createDirectory(headersDir, true);
            auto copyModuleMap = [&](std::string const &sourcePath, std::string const &destName, bool publicOnly) {
                std::vector<uint8_t> bytes;
                if (!filesystem->read(&bytes, sourcePath)) {
                    return;
                }
                if (publicOnly) {
                    // Consumers only need the target's public headers (the
                    // ones under include/Public, which the packaging script
                    // copies into the framework). Shipping the full map
                    // makes downstream Swift compiles import internal C++
                    // headers that can collide with the consumer's own
                    // definitions of the same types.
                    std::string text(bytes.begin(), bytes.end());
                    std::string filtered;
                    bool foundPublic = false;
                    std::string::size_type start = 0;
                    while (start <= text.size()) {
                        std::string::size_type end = text.find('\n', start);
                        std::string line = text.substr(start, end == std::string::npos ? std::string::npos : end - start);
                        std::string::size_type headerAt = line.find("header \"");
                        if (headerAt != std::string::npos) {
                            std::string::size_type begin = headerAt + 8;
                            std::string::size_type close = line.find('"', begin);
                            if (close != std::string::npos) {
                                std::string headerPath = line.substr(begin, close - begin);
                                if (headerPath.find("/include/Public/") != std::string::npos) {
                                    foundPublic = true;
                                    filtered += "  header \"" + FSUtil::GetBaseName(headerPath) + "\"\n";
                                    start = (end == std::string::npos ? text.size() + 1 : end + 1);
                                    continue;
                                }
                                start = (end == std::string::npos ? text.size() + 1 : end + 1);
                                continue;
                            }
                        }
                        filtered += line + "\n";
                        if (end == std::string::npos) {
                            break;
                        }
                        start = end + 1;
                    }
                    if (foundPublic) {
                        std::vector<uint8_t> filteredBytes(filtered.begin(), filtered.end());
                        filesystem->write(filteredBytes, headersDir + "/" + destName);
                        return;
                    }
                }
                filesystem->write(bytes, headersDir + "/" + destName);
            };
            for (auto const &entry : built) {
                if (!entry.second.moduleMapPath.empty()) {
                    copyModuleMap(entry.second.moduleMapPath, FSUtil::GetBaseName(entry.second.moduleMapPath), true);
                }
            }
            for (std::string const &mapPath : externalModuleMaps) {
                std::string destName = FSUtil::GetBaseName(mapPath);
                if (destName == "module.modulemap") {
                    // Name it after the module it defines so it does not
                    // collide with the framework's own module.modulemap.
                    std::vector<uint8_t> bytes;
                    if (filesystem->read(&bytes, mapPath)) {
                        std::string text(bytes.begin(), bytes.end());
                        std::string::size_type at = text.find("module ");
                        if (at != std::string::npos) {
                            std::string::size_type begin = at + 7;
                            std::string::size_type end = text.find_first_of(" \t\r\n{", begin);
                            if (end != std::string::npos && end > begin) {
                                destName = text.substr(begin, end - begin) + ".modulemap";
                            }
                        }
                    }
                }
                copyModuleMap(mapPath, destName, false);
            }
        }
        if (dwarfFormat) {
            std::string dsymutilPath = FindToolchainTool(filesystem, *developerRoot, "dsymutil");
            std::string binaryPath = frameworkDir + "/" + product->name;
            std::string dsymCmd = ShellQuote(dsymutilPath) + " " + ShellQuote(binaryPath) + " -o " + ShellQuote(productsDir + "/" + product->name + ".framework.dSYM");
            // Best effort: the consumer script treats the dSYM as optional.
            RunShell(dsymCmd + " > " + ShellQuote(tmpDir + "/dsymutil.log") + " 2>&1");
        }
    }

    printf("** BUILD SUCCEEDED **\n");
    return 0;
}
