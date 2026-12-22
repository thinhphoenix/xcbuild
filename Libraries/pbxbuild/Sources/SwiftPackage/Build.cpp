/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

/*
 * SwiftPM build support shared by the driver and by project builds.
 *
 * For xcodebuild invocations inside a package (ExpoModulesJSI's
 * build-xcframework.sh runs `xcodebuild build -scheme <Pkg>` from the
 * package directory during a CocoaPods script phase), real xcodebuild
 * synthesizes a scheme from the manifest; we do the equivalent by driving
 * the Linux `swift package describe/dump-package` tools and building each
 * target directly with the devdir clang/swiftc shims, producing the
 * layout Xcode's SPM build produces:
 *
 *   <SYMROOT>/<Config>-<sdk>/PackageFrameworks/<Product>.framework/
 *   <SYMROOT>/<Config>-<sdk>/<Product>.swiftmodule/
 *   <OBJROOT>/GeneratedModuleMaps-<sdk>/<Target>-Swift.h
 *
 * Project builds use the same engine to build the package products an app
 * target depends on.
 *
 * Scope: manifest parsing via dump-package/describe, the target graph
 * across the package's dependencies (local path packages and remote
 * packages fetched by `swift package resolve`), Swift and Clang targets,
 * dynamic/static/automatic library products, and binary targets backed by an
 * XCFramework slice. Plugins and executable products are rejected loudly.
 */

#include <pbxbuild/SwiftPackage/Build.h>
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
#include <cctype>
#include <cstdlib>
#include <functional>
#include <cstdio>
#include <map>
#include <set>
#include <string>
#include <vector>

#if !_WIN32
#include <sys/wait.h>
#include <unistd.h>
#else
#include <direct.h>
#endif

using pbxbuild::SwiftPackage::Build;
using pbxbuild::SwiftPackage::BuildParameters;
using pbxbuild::SwiftPackage::ProductArtifacts;
using libutil::Filesystem;
using libutil::FSUtil;

BuildParameters::
BuildParameters() :
    configuration("Debug"),
    sdk        ("iphoneos"),
    arch       ("arm64")
{
}

ProductArtifacts::
ProductArtifacts()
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

/*
 * A target from any package in the graph. `package` is the package identity,
 * and `dependencies` are resolved keys "<package>/<target>".
 */
struct SPMTarget {
    std::string package;
    std::string packagePath;
    std::string name;
    std::string c99name;
    std::string type;       // describe: library / test / binary / ...
    std::string moduleType; // describe: SwiftTarget / ClangTarget / BinaryTarget / ...
    std::string path;       // relative to package dir (may be empty)
    std::vector<std::string> sources; // relative to path
    std::vector<std::string> dependencies;

    /* Raw dependency lists before resolution. */
    std::vector<std::string> targetDependencies;  // names in the same package
    std::vector<std::string> productDependencies; // product names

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

struct PackageInfo {
    std::string identity;
    std::string name;
    std::string path;
    std::vector<std::pair<std::string, std::string>> localDependencies;  // identity, path
    std::vector<std::pair<std::string, std::string>> remoteDependencies; // identity, url
};

struct ProductInfo {
    std::string name;
    std::string type; // dynamic / static / automatic / executable / ""
    std::string package;
    std::vector<std::string> targets;
};

struct BuiltTarget {
    std::vector<std::string> objects;
    std::vector<std::string> archives;

    std::string swiftmoduleDir;
    std::string moduleMapPath;

    /* Transitive, including this target. */
    std::vector<std::string> swiftmoduleDirs;
    std::vector<std::string> moduleMaps;
    std::vector<std::string> headerSearchPaths;
    std::vector<std::string> linkedLibraries;
    std::vector<std::string> linkedFrameworks;
    std::vector<std::string> linkerFlags;
};

std::string
SanitizeName(std::string const &name)
{
    std::string out = name;
    for (char &c : out) {
        if (c == '/' || c == ' ' || c == ':') {
            c = '-';
        }
    }
    return out;
}

void
AppendUnique(std::vector<std::string> *values, std::vector<std::string> const &more)
{
    for (std::string const &value : more) {
        if (std::find(values->begin(), values->end(), value) == values->end()) {
            values->push_back(value);
        }
    }
}

std::string
FindSwiftPackage(Filesystem const *filesystem, std::string const &pathValue, std::string const &homeDirectory)
{
    if (char const *envValue = getenv("SWIFT_PACKAGE")) {
        if (*envValue != '\0' && PathExists(filesystem, envValue)) {
            return envValue;
        }
    }
    // PATH lookup.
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
    // Known Linux Swift toolchain locations under user homes.
    std::vector<std::string> homes;
    if (!homeDirectory.empty()) {
        homes.push_back(homeDirectory);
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
CommandLineSetting(BuildParameters const &parameters, std::string const &name)
{
    auto it = parameters.settings.find(name);
    if (it != parameters.settings.end()) {
        return it->second;
    }
    return ext::nullopt;
}

} // anonymous namespace

ext::optional<ProductArtifacts> Build::
Run(BuildParameters const &parameters, process::User const *user, process::Context const *processContext, Filesystem *filesystem)
{
    std::string cwd = processContext != nullptr ? processContext->currentDirectory() : std::string();
    if (cwd.empty() || !FSUtil::IsAbsolutePath(cwd)) {
        char buffer[4096];
#if _WIN32
        if (_getcwd(buffer, sizeof(buffer)) != nullptr) {
#else
        if (getcwd(buffer, sizeof(buffer)) != nullptr) {
#endif
            cwd = buffer;
        }
    }
    std::string packageDir = parameters.packageDirectory.empty() ? cwd : parameters.packageDirectory;

    std::string configuration = parameters.configuration.empty() ? "Debug" : parameters.configuration;
    std::string sdkName = parameters.sdk.empty() ? "iphoneos" : parameters.sdk;
    std::string arch = parameters.arch.empty() ? "arm64" : parameters.arch;
    {
        std::string::size_type space = arch.find_first_of(" ,\t");
        if (space != std::string::npos) {
            arch = arch.substr(0, space);
        }
    }

    std::string derivedData;
    if (!parameters.derivedDataPath.empty()) {
        derivedData = FSUtil::ResolveRelativePath(parameters.derivedDataPath, cwd);
    } else {
        derivedData = cwd + "/.build";
    }

    /* clean action for SPM builds: wipe the derived data directory. */
    bool wantsBuild = false;
    bool wantsClean = false;
    for (auto const &action : parameters.actions) {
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
            return ProductArtifacts();
        }
    }

    /* Locate swift-package (Linux SwiftPM) and the SDK. */
    std::string pathValue;
    if (processContext != nullptr) {
        pathValue = processContext->environmentVariable("PATH").value_or("");
    }
    std::string homeDirectory;
    if (user != nullptr) {
        homeDirectory = user->userHomeDirectory().value_or("");
    }
    if (homeDirectory.empty()) {
        if (char const *home = getenv("HOME")) {
            homeDirectory = home;
        }
    }
    std::string swiftPackage = FindSwiftPackage(filesystem, pathValue, homeDirectory);
    if (swiftPackage.empty()) {
        fprintf(stderr, "error: swift-package not found (install a Linux Swift toolchain or set SWIFT_PACKAGE)\n");
        return ext::nullopt;
    }

    ext::optional<std::string> developerRoot = xcsdk::Environment::DeveloperRoot(user, processContext, filesystem);
    if (!developerRoot) {
        fprintf(stderr, "error: unable to find developer dir (set DEVELOPER_DIR)\n");
        return ext::nullopt;
    }
    auto sdkConfig = xcsdk::Configuration::Load(filesystem, xcsdk::Configuration::DefaultPaths(user, processContext));
    auto manager = xcsdk::SDK::Manager::Open(filesystem, *developerRoot, sdkConfig);
    if (manager == nullptr) {
        fprintf(stderr, "error: unable to open developer directory '%s'\n", developerRoot->c_str());
        return ext::nullopt;
    }
    xcsdk::SDK::Target::shared_ptr sdkTarget = manager->findTarget(filesystem, sdkName);
    if (sdkTarget == nullptr) {
        fprintf(stderr, "error: cannot find sdk '%s'\n", sdkName.c_str());
        return ext::nullopt;
    }
    std::string sdkPath = sdkTarget->path();
    std::string sdkCanonical = sdkTarget->canonicalName().value_or(sdkName);

    std::string swiftcPath = FindToolchainTool(filesystem, *developerRoot, "swiftc");
    std::string clangPath = FindToolchainTool(filesystem, *developerRoot, "clang");
    std::string clangxxPath = FindToolchainTool(filesystem, *developerRoot, "clang++");
    std::string libtoolPath = FindToolchainTool(filesystem, *developerRoot, "libtool");

    std::string tmpDir = derivedData + "/xcbuild-spm";
    filesystem->createDirectory(tmpDir, true);

    /*
     * Load the package graph. Packages are keyed by identity; targets by
     * "<package>/<target>". Local path dependencies are loaded directly from
     * the manifest; remote dependencies are fetched with `swift package
     * resolve` into a scratch directory inside derived data.
     */
    std::map<std::string, PackageInfo> packages;
    std::map<std::string, std::string> packagePaths; // path -> identity
    std::map<std::string, SPMTarget> targets;
    std::map<std::string, std::map<std::string, std::vector<std::string>>> productIndex; // product -> package -> targets
    std::vector<ProductInfo> productList;
    std::map<std::string, std::string> platformVersions;
    std::string rootCxxLanguageStandard;
    std::string rootCLanguageStandard;
    std::vector<std::string> rootSwiftLanguageVersions;
    int packageCounter = 0;

    std::function<bool(std::string const &, std::string const &)> loadPackage = [&](std::string const &pathIn, std::string const &identityIn) -> bool {
        std::string path = FSUtil::NormalizePath(pathIn);
        auto existing = packagePaths.find(path);
        if (existing != packagePaths.end()) {
            return true;
        }

        std::string identity = identityIn.empty() ? FSUtil::GetBaseName(path) : identityIn;
        if (packages.count(identity) != 0 && packages[identity].path != path) {
            identity = identity + "-" + std::to_string(packageCounter);
        }
        packagePaths[path] = identity;

        int counter = packageCounter++;
        std::string describePath = tmpDir + "/describe-" + std::to_string(counter) + ".json";
        std::string dumpPath = tmpDir + "/dump-" + std::to_string(counter) + ".json";
        std::unique_ptr<plist::Object> describeRoot = RunSwiftPMJson(filesystem, swiftPackage, path, "describe --type json", describePath);
        std::unique_ptr<plist::Object> dumpRoot = RunSwiftPMJson(filesystem, swiftPackage, path, "dump-package", dumpPath);
        if (!describeRoot || !dumpRoot) {
            return false;
        }
        plist::Dictionary const *describe = AsDict(describeRoot.get());
        plist::Dictionary const *dump = AsDict(dumpRoot.get());
        if (describe == nullptr || dump == nullptr) {
            fprintf(stderr, "error: swift-package output is not a JSON object\n");
            return false;
        }

        if (packages.empty()) {
            rootCxxLanguageStandard = DictString(dump, "cxxLanguageStandard");
            if (rootCxxLanguageStandard.empty()) {
                rootCxxLanguageStandard = DictString(describe, "cxx_language_standard");
            }
            rootCLanguageStandard = DictString(dump, "cLanguageStandard");
            rootSwiftLanguageVersions = DictStringList(describe, "swift_languages_versions");
            if (rootSwiftLanguageVersions.empty()) {
                rootSwiftLanguageVersions = DictStringList(dump, "swiftLanguageVersions");
            }

            /* The root package's platforms set the deployment target. */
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
        }

        PackageInfo info;
        info.identity = identity;
        info.name = DictString(dump, "name");
        info.path = path;

        /* Package dependencies from the manifest. */
        if (auto *dependencies = describe->value<plist::Array>("dependencies")) {
            for (size_t n = 0; n < dependencies->count(); n++) {
                auto *dependency = dependencies->value<plist::Dictionary>(n);
                if (dependency == nullptr) {
                    continue;
                }
                std::string depIdentity = DictString(dependency, "identity");
                std::string depPath = DictString(dependency, "path");
                std::string depURL = DictString(dependency, "url");
                if (!depPath.empty()) {
                    info.localDependencies.push_back({ depIdentity, depPath });
                } else if (!depURL.empty()) {
                    info.remoteDependencies.push_back({ depIdentity, depURL });
                }
            }
        }

        /* Products of this package. */
        if (auto *productArray = describe->value<plist::Array>("products")) {
            for (size_t n = 0; n < productArray->count(); n++) {
                auto *entry = productArray->value<plist::Dictionary>(n);
                if (entry == nullptr) {
                    continue;
                }
                ProductInfo product;
                product.name = DictString(entry, "name");
                product.package = identity;
                if (auto *typeDict = entry->value<plist::Dictionary>("type")) {
                    if (auto *library = typeDict->value<plist::Array>("library")) {
                        if (auto *kind = library->value<plist::String>(0)) {
                            product.type = kind->value();
                        }
                    }
                }
                for (std::string const &targetName : DictStringList(entry, "targets")) {
                    product.targets.push_back(identity + "/" + targetName);
                }
                productList.push_back(product);
                for (std::string const &targetKey : product.targets) {
                    productIndex[product.name][identity].push_back(targetKey);
                }
            }
        }

        /* Targets of this package. */
        std::map<std::string, SPMTarget> packageTargets;
        if (auto *targetArray = describe->value<plist::Array>("targets")) {
            for (size_t n = 0; n < targetArray->count(); n++) {
                auto *entry = targetArray->value<plist::Dictionary>(n);
                if (entry == nullptr) {
                    continue;
                }
                SPMTarget target;
                target.package = identity;
                target.packagePath = path;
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
                for (std::string const &productName : DictStringList(entry, "product_dependencies")) {
                    target.productDependencies.push_back(productName);
                }
                if (auto *deps = entry->value<plist::Array>("target_dependencies")) {
                    for (size_t d = 0; d < deps->count(); d++) {
                        plist::Object const *depObject = deps->value(d);
                        if (auto *depName = plist::CastTo<plist::String>(depObject)) {
                            target.targetDependencies.push_back(depName->value());
                        } else if (auto *depDict = plist::CastTo<plist::Dictionary>(depObject)) {
                            if (auto *byName = depDict->value<plist::Array>("byName")) {
                                if (auto *depName = byName->value<plist::String>(0)) {
                                    target.targetDependencies.push_back(depName->value());
                                }
                            }
                            if (auto *product = depDict->value<plist::Array>("product")) {
                                if (auto *depName = product->value<plist::String>(0)) {
                                    target.productDependencies.push_back(depName->value());
                                }
                            }
                        }
                    }
                }
                packageTargets[target.name] = target;
            }
        }

        /* Settings from dump-package. */
        if (auto *targetArray = dump->value<plist::Array>("targets")) {
            for (size_t n = 0; n < targetArray->count(); n++) {
                auto *entry = targetArray->value<plist::Dictionary>(n);
                if (entry == nullptr) {
                    continue;
                }
                auto found = packageTargets.find(DictString(entry, "name"));
                if (found == packageTargets.end()) {
                    continue;
                }
                SPMTarget &target = found->second;
                std::string targetDir = path + "/" + target.path;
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
                            std::string headerPath = DictString(kindValue, "_0");
                            if (!headerPath.empty()) {
                                std::string resolved = (!headerPath.empty() && headerPath[0] == '/') ? headerPath : targetDir + "/" + headerPath;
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

        for (auto const &entry : packageTargets) {
            targets[identity + "/" + entry.first] = entry.second;
        }
        packages[identity] = info;

        /* Recurse into local path dependencies. */
        for (auto const &dependency : info.localDependencies) {
            if (!loadPackage(dependency.second, dependency.first)) {
                return false;
            }
        }
        return true;
    };

    std::string rootIdentity = FSUtil::GetBaseName(FSUtil::NormalizePath(packageDir));
    if (!loadPackage(packageDir, rootIdentity)) {
        return ext::nullopt;
    }

    /* Fetch remote dependencies into a scratch directory if any are referenced. */
    std::vector<std::pair<std::string, std::string>> remoteDependencies;
    for (auto const &entry : packages) {
        for (auto const &dependency : entry.second.remoteDependencies) {
            remoteDependencies.push_back(dependency);
        }
    }
    {
        std::string scratchPath = tmpDir + "/scratch";
        bool resolved = false;
        for (auto const &dependency : remoteDependencies) {
            if (packages.count(dependency.first) != 0) {
                continue;
            }
            if (!resolved) {
                fprintf(stderr, "[SPM] resolving package dependencies\n");
                std::string cmd = "cd " + ShellQuote(packageDir) + " && " + ShellQuote(swiftPackage) +
                    " --scratch-path " + ShellQuote(scratchPath) + " resolve";
                if (RunShell(cmd + " > " + ShellQuote(tmpDir + "/resolve.log") + " 2>&1") != 0) {
                    std::vector<uint8_t> bytes;
                    if (filesystem->read(&bytes, tmpDir + "/resolve.log")) {
                        fprintf(stderr, "%s", std::string(bytes.begin(), bytes.end()).c_str());
                    }
                    fprintf(stderr, "error: unable to resolve Swift package dependencies\n");
                    return ext::nullopt;
                }
                resolved = true;
            }

            std::string checkouts = scratchPath + "/checkouts";
            std::string candidate = checkouts + "/" + dependency.first;
            if (!PathExists(filesystem, candidate)) {
                /* Fall back to matching the repository name from the URL. */
                std::string url = dependency.second;
                while (!url.empty() && (url.back() == '/' || url.back() == '.')) {
                    url.pop_back();
                }
                std::string repo = FSUtil::GetBaseName(url);
                if (repo.size() > 4 && repo.substr(repo.size() - 4) == ".git") {
                    repo = repo.substr(0, repo.size() - 4);
                }
                candidate = checkouts + "/" + repo;
            }
            if (!PathExists(filesystem, candidate)) {
                fprintf(stderr, "error: resolved package '%s' not found in %s\n", dependency.first.c_str(), checkouts.c_str());
                return ext::nullopt;
            }
            if (!loadPackage(candidate, dependency.first)) {
                return ext::nullopt;
            }
        }
    }

    /*
     * Resolve each target's dependencies to qualified keys. Target names are
     * in the same package; product names are looked up across the graph.
     */
    for (auto &entry : targets) {
        SPMTarget &target = entry.second;
        std::vector<std::string> resolved;
        for (std::string const &name : target.targetDependencies) {
            std::string key = target.package + "/" + name;
            if (targets.count(key) != 0) {
                resolved.push_back(key);
            } else {
                fprintf(stderr, "error: SPM target dependency '%s' of '%s' not found\n", name.c_str(), entry.first.c_str());
                return ext::nullopt;
            }
        }
        for (std::string const &name : target.productDependencies) {
            auto product = productIndex.find(name);
            if (product == productIndex.end()) {
                fprintf(stderr, "error: SPM product dependency '%s' of '%s' not found (binary or plugin dependencies are not supported)\n", name.c_str(), entry.first.c_str());
                return ext::nullopt;
            }
            std::string owner;
            if (product->second.size() == 1) {
                owner = product->second.begin()->first;
            } else {
                /* Prefer a package this one depends on, else the first. */
                PackageInfo const &info = packages[target.package];
                for (auto const &candidate : product->second) {
                    for (auto const &dependency : info.localDependencies) {
                        if (dependency.first == candidate.first) {
                            owner = candidate.first;
                        }
                    }
                }
                if (owner.empty()) {
                    owner = product->second.begin()->first;
                    fprintf(stderr, "warning: SPM product '%s' is provided by multiple packages; using '%s'\n", name.c_str(), owner.c_str());
                }
            }
            AppendUnique(&resolved, product->second[owner]);
        }
        std::sort(resolved.begin(), resolved.end());
        resolved.erase(std::unique(resolved.begin(), resolved.end()), resolved.end());
        target.dependencies = resolved;
    }

    /* Platform (SDK) -> SwiftPM platform name / triple OS component. */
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
        return ext::nullopt;
    }
    std::string deploymentTarget = platformVersions.count(platformName) ? platformVersions[platformName] : sdkTarget->defaultDeploymentTarget().value_or("12.0");
    std::string triple = arch + "-apple-" + tripleOS + deploymentTarget + (isSimulator ? "-simulator" : "");

    /* Pick the product: by -scheme, else the first library product. */
    std::string schemeName = parameters.scheme;
    ProductInfo const *product = nullptr;
    for (auto const &candidate : productList) {
        if (!schemeName.empty()) {
            if (candidate.name == schemeName) {
                product = &candidate;
                break;
            }
        } else if (candidate.package == rootIdentity &&
                   (candidate.type == "dynamic" || candidate.type == "static" || candidate.type == "automatic" || candidate.type.empty())) {
            product = &candidate;
            break;
        }
    }
    if (product == nullptr && schemeName.empty()) {
        for (auto const &candidate : productList) {
            if (candidate.type == "dynamic" || candidate.type == "static" || candidate.type == "automatic" || candidate.type.empty()) {
                product = &candidate;
                break;
            }
        }
    }
    if (product == nullptr) {
        fprintf(stderr, "error: no library product matches scheme '%s'\n", schemeName.c_str());
        return ext::nullopt;
    }
    if (product->type == "executable") {
        fprintf(stderr, "error: SPM executable products are not supported by the xcbuild driver yet\n");
        return ext::nullopt;
    }
    bool dynamicProduct = product->type == "dynamic";

    std::string cxxLanguageStandard = rootCxxLanguageStandard;
    std::string cLanguageStandard = rootCLanguageStandard;
    std::vector<std::string> swiftLanguageVersions = rootSwiftLanguageVersions;

    /* Output locations (mirroring Xcode's SPM build layout). */
    std::string symroot = CommandLineSetting(parameters, "SYMROOT").value_or(derivedData + "/Build/Products");
    std::string objroot = CommandLineSetting(parameters, "OBJROOT").value_or(derivedData + "/Build/Intermediates.noindex");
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
    if (auto value = CommandLineSetting(parameters, "OTHER_LDFLAGS")) {
        std::vector<std::string> tokens = TokenizeSettingValue(*value);
        for (size_t n = 0; n < tokens.size(); n++) {
            otherLdflags += (n ? " " : "") + ShellQuote(tokens[n]);
        }
    }
    bool dwarfFormat = CommandLineSetting(parameters, "DEBUG_INFORMATION_FORMAT").value_or("").find("dwarf") != std::string::npos;

    std::map<std::string, BuiltTarget> built;
    std::set<std::string> visiting;
    // Module maps referenced from Swift target flags (e.g. Expo's generated
    // `jsi` map via unsafeFlags). Consumers of the framework need these
    // registered to import the Swift module, so they are shipped inside the
    // framework's Headers directory during assembly below.
    std::vector<std::string> externalModuleMaps;

    auto runLogged = [&](std::string const &label, std::string const &cmd) -> bool {
        std::string logPath = tmpDir + "/" + SanitizeName(label) + ".log";
        std::string full = cmd + " > " + ShellQuote(logPath) + " 2>&1";
        fprintf(stderr, "[SPM] %s\n", label.c_str());
        if (RunShell(full) != 0) {
            fprintf(stderr, "[SPM] failed command: %s\n", cmd.c_str());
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

    auto readLog = [&](std::string const &label) -> std::string {
        std::vector<uint8_t> bytes;
        if (filesystem->read(&bytes, tmpDir + "/" + SanitizeName(label) + ".log")) {
            return std::string(bytes.begin(), bytes.end());
        }
        return "";
    };

    /*
     * Swift rejects public extensions on C++ types under library evolution
     * when the types come through the synthesized __ObjC module (Linux
     * importer). Real Xcode/SPM builds accept this package, so retry once
     * without -enable-library-evolution and the upcoming/experimental
     * features (the resulting module otherwise fails to import in consumers
     * that do not enable the same features: "no such module").
     */
    auto runSwiftWithRetry = [&](std::string const &label, std::string const &cmd, std::string const &moduleCacheDir) -> bool {
        if (runLogged(label, cmd)) {
            return true;
        }
        std::string logText = readLog(label);
        std::string libEvoToken = "'-enable-library-evolution'";
        if (logText.find("do not support library evolution") == std::string::npos ||
            cmd.find(libEvoToken) == std::string::npos) {
            return false;
        }

        fprintf(stderr, "[SPM] retrying '%s' without -enable-library-evolution and upcoming/experimental features (C++ interop limitation)\n", label.c_str());
        std::string retryCmd = cmd;
        std::string::size_type at = retryCmd.find(libEvoToken);
        retryCmd.erase(at, libEvoToken.size());
        // These flags are emitted unquoted with a quoted value, unlike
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
        return runLogged(label + "-nolibevo", retryCmd);
    };

    std::function<bool(std::string const &)> buildTarget = [&](std::string const &key) -> bool {
        if (built.count(key)) {
            return true;
        }
        auto found = targets.find(key);
        if (found == targets.end()) {
            fprintf(stderr, "error: SPM target '%s' not found in the package graph\n", key.c_str());
            return false;
        }
        if (!visiting.insert(key).second) {
            fprintf(stderr, "error: SPM dependency cycle at '%s'\n", key.c_str());
            return false;
        }
        SPMTarget &target = found->second;
        std::string targetDir = target.packagePath + "/" + target.path;
        std::string safeKey = SanitizeName(key);

        BuiltTarget builtTarget;
        for (std::string const &dep : target.dependencies) {
            if (!buildTarget(dep)) {
                return false;
            }
            BuiltTarget const &depTarget = built[dep];
            AppendUnique(&builtTarget.objects, depTarget.objects);
            AppendUnique(&builtTarget.archives, depTarget.archives);
            AppendUnique(&builtTarget.swiftmoduleDirs, depTarget.swiftmoduleDirs);
            AppendUnique(&builtTarget.moduleMaps, depTarget.moduleMaps);
            AppendUnique(&builtTarget.headerSearchPaths, depTarget.headerSearchPaths);
            AppendUnique(&builtTarget.linkedLibraries, depTarget.linkedLibraries);
            AppendUnique(&builtTarget.linkedFrameworks, depTarget.linkedFrameworks);
            /*
             * Linker flags are token sequences (`-Xlinker -undefined
             * -Xlinker dynamic_lookup`); deduplicating single tokens drops a
             * repeated `-Xlinker` and corrupts the pair.
             */
            builtTarget.linkerFlags.insert(builtTarget.linkerFlags.end(), depTarget.linkerFlags.begin(), depTarget.linkerFlags.end());
        }

        if (target.type == "binary" || target.moduleType == "BinaryTarget") {
            std::string artifactPath = targetDir;
            if (FSUtil::GetFileExtension(artifactPath) != "xcframework") {
                // The path may point at an .artifactbundle or a directory
                // containing the XCFramework.
                std::vector<std::string> candidates;
                filesystem->readDirectory(artifactPath, false, [&](std::string const &entry) -> bool {
                    if (FSUtil::GetFileExtension(entry) == "xcframework") {
                        candidates.push_back(artifactPath + "/" + entry);
                    }
                    return true;
                });
                if (!candidates.empty()) {
                    artifactPath = candidates.front();
                }
            }
            if (FSUtil::GetFileExtension(artifactPath) != "xcframework") {
                fprintf(stderr, "error: SPM binary target '%s' is not an XCFramework\n", key.c_str());
                return false;
            }

            /* Pick the slice for this SDK (device or simulator). */
            std::string slicePath;
            filesystem->readDirectory(artifactPath, false, [&](std::string const &entry) -> bool {
                bool startsIOS = entry.rfind("ios-", 0) == 0;
                bool simulator = entry.find("simulator") != std::string::npos;
                if (startsIOS && simulator == isSimulator) {
                    slicePath = artifactPath + "/" + entry;
                    return false;
                }
                return true;
            });
            if (slicePath.empty()) {
                fprintf(stderr, "error: no iOS slice in binary target '%s'\n", key.c_str());
                return false;
            }

            std::string sliceFramework;
            filesystem->readDirectory(slicePath, false, [&](std::string const &entry) -> bool {
                if (FSUtil::GetFileExtension(entry) == "framework") {
                    sliceFramework = slicePath + "/" + entry;
                    return false;
                }
                return true;
            });
            if (!sliceFramework.empty()) {
                std::string binaryName = FSUtil::GetBaseNameWithoutExtension(sliceFramework);
                builtTarget.archives.push_back(sliceFramework + "/" + binaryName);
                builtTarget.headerSearchPaths.push_back(sliceFramework + "/Headers");
                std::string moduleMap = sliceFramework + "/Modules/module.modulemap";
                if (PathExists(filesystem, moduleMap)) {
                    builtTarget.moduleMaps.push_back(moduleMap);
                }
                std::string modulesDir = sliceFramework + "/Modules";
                if (PathExists(filesystem, modulesDir)) {
                    filesystem->readDirectory(modulesDir, false, [&](std::string const &entry) -> bool {
                        if (FSUtil::GetFileExtension(entry) == "swiftmodule") {
                            builtTarget.swiftmoduleDirs.push_back(modulesDir + "/" + entry);
                        }
                        return true;
                    });
                }
            } else {
                /* Framework-less slice: a static library plus headers. */
                std::string library;
                filesystem->readDirectory(slicePath, false, [&](std::string const &entry) -> bool {
                    if (FSUtil::GetFileExtension(entry) == "a") {
                        library = slicePath + "/" + entry;
                        return false;
                    }
                    return true;
                });
                if (library.empty()) {
                    fprintf(stderr, "error: binary target '%s' has no framework or static library in its slice\n", key.c_str());
                    return false;
                }
                builtTarget.archives.push_back(library);
                std::string headers = slicePath + "/Headers";
                if (PathExists(filesystem, headers)) {
                    builtTarget.headerSearchPaths.push_back(headers);
                    std::string moduleMap = headers + "/module.modulemap";
                    if (PathExists(filesystem, moduleMap)) {
                        builtTarget.moduleMaps.push_back(moduleMap);
                    }
                }
            }

            built[key] = builtTarget;
            return true;
        }

        bool isSwift = target.moduleType == "SwiftTarget";
        bool isClang = target.moduleType == "ClangTarget";
        std::string objectsDir = objroot + "/" + safeKey + "/Objects-normal/" + arch;
        filesystem->createDirectory(objectsDir, true);

        if (isClang) {
            // SwiftPM implicitly adds the target's include/ directory
            // to the header search path for C-family targets.
            std::vector<std::string> cxxIncludes = target.cxxHeaderSearchPaths;
            std::vector<std::string> cIncludes = target.cHeaderSearchPaths;
            std::string implicitInclude = targetDir + "/include";
            if (PathExists(filesystem, implicitInclude)) {
                AppendUnique(&cxxIncludes, { implicitInclude });
                AppendUnique(&cIncludes, { implicitInclude });
            }
            AppendUnique(&cxxIncludes, builtTarget.headerSearchPaths);
            AppendUnique(&cIncludes, builtTarget.headerSearchPaths);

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
                    for (auto const &inc : cxxIncludes) {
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
                    for (auto const &inc : cIncludes) {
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
                for (auto const &moduleMap : builtTarget.moduleMaps) {
                    cmd += " -fmodule-map-file=" + ShellQuote(moduleMap);
                }
                cmd += " -c " + ShellQuote(sourcePath) + " -o " + ShellQuote(objectPath);
                if (!runLogged("clang-" + safeKey + "-" + std::to_string(index), cmd)) {
                    return false;
                }
                builtTarget.objects.push_back(objectPath);
            }

            // Generate a module map for this Clang target (as SwiftPM
            // does in GeneratedModuleMaps) listing the headers under
            // its include/ directory, so dependents can import it.
            {
                std::string includeDir = targetDir + "/include";
                std::vector<std::string> headers;
                std::vector<std::string> stack { includeDir };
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
                    std::string moduleMapPath = generatedMapsDir + "/" + target.c99name + ".modulemap";
                    std::vector<uint8_t> bytes(modulemap.begin(), modulemap.end());
                    filesystem->write(bytes, moduleMapPath);
                    builtTarget.moduleMapPath = moduleMapPath;
                    builtTarget.moduleMaps.push_back(moduleMapPath);
                }
            }
            AppendUnique(&builtTarget.headerSearchPaths, cIncludes);
            AppendUnique(&builtTarget.headerSearchPaths, cxxIncludes);
        } else if (isSwift) {
            std::string tripleDirName = arch + "-apple-" + tripleOS + (isSimulator ? "-simulator" : "");
            std::string swiftmoduleBundleDir = productsDir + "/" + target.c99name + ".swiftmodule";
            filesystem->createDirectory(swiftmoduleBundleDir, true);
            std::string modulePath = swiftmoduleBundleDir + "/" + tripleDirName + ".swiftmodule";
            std::string generatedHeader = generatedMapsDir + "/" + target.c99name + "-Swift.h";
            std::string objectPath = objectsDir + "/" + target.c99name + ".o";
            std::string moduleCacheDir = objroot + "/ModuleCache/" + safeKey;

            std::string flags = ShellQuote(swiftcPath) +
                " -module-name " + ShellQuote(target.c99name) +
                " -sdk " + ShellQuote(sdkPath) +
                " -target " + ShellQuote(triple) +
                " -parse-as-library";
            if (!swiftLanguageVersions.empty()) {
                flags += " -language-mode " + ShellQuote(swiftLanguageVersions.front());
            }
            if (target.interoperabilityCxx && !HasFlag(target.swiftFlags, "-enable-experimental-cxx-interop") && !HasFlag(target.swiftFlags, "-cxx-interoperability-mode=default")) {
                flags += " -cxx-interoperability-mode=default";
            }
            for (auto const &feature : target.upcomingFeatures) {
                flags += " -enable-upcoming-feature " + ShellQuote(feature);
            }
            for (auto const &feature : target.experimentalFeatures) {
                flags += " -enable-experimental-feature " + ShellQuote(feature);
            }
            flags += (configuration == "Debug" ? " -Onone" : " -O");
            if (dwarfFormat || configuration != "Debug") {
                flags += " -g";
            }
            flags += " -Xcc -I" + ShellQuote(generatedMapsDir);
            for (auto const &inc : target.swiftHeaderSearchPaths) {
                flags += " -Xcc -I" + ShellQuote(inc);
            }
            for (auto const &inc : builtTarget.headerSearchPaths) {
                flags += " -Xcc -I" + ShellQuote(inc);
            }
            for (auto const &def : target.swiftDefines) {
                flags += " " + ShellQuote(def);
            }
            for (auto const &flag : target.swiftFlags) {
                flags += " " + ShellQuote(flag);
                std::string const prefix = "-fmodule-map-file=";
                if (flag.compare(0, prefix.size(), prefix) == 0) {
                    externalModuleMaps.push_back(flag.substr(prefix.size()));
                }
            }
            for (auto const &dir : builtTarget.swiftmoduleDirs) {
                // -I points at the directory containing <Module>.swiftmodule.
                flags += " -I " + ShellQuote(FSUtil::GetDirectoryName(dir));
            }
            for (auto const &moduleMap : builtTarget.moduleMaps) {
                flags += " -Xcc -fmodule-map-file=" + ShellQuote(moduleMap);
            }
            flags += " -module-cache-path " + ShellQuote(moduleCacheDir);

            std::string moduleCmd = flags +
                " -emit-module -emit-module-path " + ShellQuote(modulePath) +
                " -emit-objc-header-path " + ShellQuote(generatedHeader);
            if (HasFlag(target.swiftFlags, "-emit-module-interface")) {
                moduleCmd += " -emit-module-interface-path " + ShellQuote(swiftmoduleBundleDir + "/" + tripleDirName + ".swiftinterface");
            }
            for (auto const &source : target.sources) {
                moduleCmd += " " + ShellQuote(targetDir + "/" + source);
            }

            std::string objectCmd = flags + " -whole-module-optimization -c";
            for (auto const &source : target.sources) {
                objectCmd += " " + ShellQuote(targetDir + "/" + source);
            }
            objectCmd += " -o " + ShellQuote(objectPath);

            std::string pathPrefix = "PATH=" + ShellQuote(FSUtil::GetDirectoryName(swiftcPath)) + ":$PATH ";
            if (!runSwiftWithRetry("swift-module-" + safeKey, pathPrefix + moduleCmd, moduleCacheDir)) {
                return false;
            }
            if (!runSwiftWithRetry("swift-object-" + safeKey, pathPrefix + objectCmd, moduleCacheDir)) {
                return false;
            }

            builtTarget.swiftmoduleDir = swiftmoduleBundleDir;
            builtTarget.swiftmoduleDirs.push_back(swiftmoduleBundleDir);
            builtTarget.objects.push_back(objectPath);
        } else {
            fprintf(stderr, "error: unsupported SPM target type '%s' for target '%s'\n", target.moduleType.c_str(), key.c_str());
            return false;
        }

        AppendUnique(&builtTarget.linkedLibraries, target.linkedLibraries);
        AppendUnique(&builtTarget.linkedFrameworks, target.linkedFrameworks);
        /* Keep repeated tokens: linker flags are pairs like -Xlinker <arg>. */
        builtTarget.linkerFlags.insert(builtTarget.linkerFlags.end(), target.linkerFlags.begin(), target.linkerFlags.end());

        built[key] = builtTarget;
        return true;
    };

    /* Collect the product's target closure (targets plus their dependencies). */
    std::set<std::string> closure;
    {
        std::function<void(std::string const &)> collect = [&](std::string const &key) {
            if (!closure.insert(key).second) {
                return;
            }
            auto found = targets.find(key);
            if (found == targets.end()) {
                return;
            }
            for (std::string const &dep : found->second.dependencies) {
                collect(dep);
            }
        };
        for (std::string const &targetKey : product->targets) {
            collect(targetKey);
        }
    }
    for (std::string const &key : closure) {
        if (!buildTarget(key)) {
            return ext::nullopt;
        }
    }

    BuiltTarget aggregate;
    bool hasSwift = false;
    for (std::string const &key : closure) {
        BuiltTarget const &builtTarget = built[key];
        AppendUnique(&aggregate.objects, builtTarget.objects);
        AppendUnique(&aggregate.archives, builtTarget.archives);
        AppendUnique(&aggregate.swiftmoduleDirs, builtTarget.swiftmoduleDirs);
        AppendUnique(&aggregate.moduleMaps, builtTarget.moduleMaps);
        AppendUnique(&aggregate.headerSearchPaths, builtTarget.headerSearchPaths);
        AppendUnique(&aggregate.linkedLibraries, builtTarget.linkedLibraries);
        AppendUnique(&aggregate.linkedFrameworks, builtTarget.linkedFrameworks);
        /* Keep repeated tokens: linker flags are pairs like -Xlinker <arg>. */
        aggregate.linkerFlags.insert(aggregate.linkerFlags.end(), builtTarget.linkerFlags.begin(), builtTarget.linkerFlags.end());
        if (targets[key].moduleType == "SwiftTarget") {
            hasSwift = true;
        }
    }

    ProductArtifacts artifacts;
    artifacts.name = product->name;
    artifacts.type = product->type;

    if (dynamicProduct) {
        std::string frameworkDir = productsDir + "/PackageFrameworks/" + product->name + ".framework";
        filesystem->createDirectory(frameworkDir, true);
        std::string frameworkBinary = frameworkDir + "/" + product->name;
        std::string installName = "@rpath/" + product->name + ".framework/" + product->name;

        std::string linkCmd;
        if (hasSwift) {
            linkCmd = ShellQuote(swiftcPath) +
                " -module-name " + ShellQuote(product->name) +
                " -sdk " + ShellQuote(sdkPath) +
                " -target " + ShellQuote(triple) +
                " -emit-library -o " + ShellQuote(frameworkBinary) +
                " -Xlinker -install_name -Xlinker " + ShellQuote(installName);
        } else {
            linkCmd = ShellQuote(clangxxPath) +
                " -arch " + ShellQuote(arch) +
                " -isysroot " + ShellQuote(sdkPath) +
                " " + deploymentFlagPrefix + ShellQuote(deploymentTarget) +
                " -dynamiclib -o " + ShellQuote(frameworkBinary) +
                " -install_name " + ShellQuote(installName);
        }
        for (std::string const &object : aggregate.objects) {
            linkCmd += " " + ShellQuote(object);
        }
        for (std::string const &archive : aggregate.archives) {
            linkCmd += " " + ShellQuote(archive);
        }
        for (std::string const &flag : aggregate.linkerFlags) {
            linkCmd += " " + ShellQuote(flag);
        }
        for (std::string const &lib : aggregate.linkedLibraries) {
            if (!lib.empty()) {
                linkCmd += " -l" + ShellQuote(lib);
            }
        }
        for (std::string const &framework : aggregate.linkedFrameworks) {
            if (!framework.empty()) {
                linkCmd += " -framework " + ShellQuote(framework);
            }
        }
        if (!otherLdflags.empty()) {
            linkCmd += " " + otherLdflags;
        }
        // swiftc locates clang for its final link via PATH; put the
        // toolchain bin first so the shim clang (and thus ld64.lld) is used
        // instead of the host GNU linker.
        linkCmd = "PATH=" + ShellQuote(FSUtil::GetDirectoryName(swiftcPath)) + ":$PATH " + linkCmd;
        if (!runLogged("link-" + product->name, linkCmd)) {
            return ext::nullopt;
        }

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

        // Ship module maps and Swift modules inside the framework so
        // downstream consumers can import it from -F alone.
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
            for (std::string const &mapPath : aggregate.moduleMaps) {
                copyModuleMap(mapPath, FSUtil::GetBaseName(mapPath), true);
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

        // Swift modules for every target in the product, in the flat
        // per-triple layout the Linux importer finds through -F.
        for (std::string const &swiftmoduleDir : aggregate.swiftmoduleDirs) {
            std::string moduleName = FSUtil::GetBaseName(swiftmoduleDir);
            std::string const suffix = ".swiftmodule";
            if (moduleName.size() > suffix.size() && moduleName.compare(moduleName.size() - suffix.size(), suffix.size(), suffix) == 0) {
                moduleName = moduleName.substr(0, moduleName.size() - suffix.size());
            }
            std::string destDir = frameworkDir + "/Modules/" + moduleName + ".swiftmodule";
            filesystem->createDirectory(destDir, true);
            filesystem->readDirectory(swiftmoduleDir, false, [&](std::string const &entry) -> bool {
                std::string from = swiftmoduleDir + "/" + entry;
                auto type = filesystem->type(from);
                if (type && *type == Filesystem::Type::File) {
                    std::vector<uint8_t> bytes;
                    if (filesystem->read(&bytes, from)) {
                        filesystem->write(bytes, destDir + "/" + entry);
                    }
                }
                return true;
            });
        }

        if (dwarfFormat) {
            std::string dsymutilPath = FindToolchainTool(filesystem, *developerRoot, "dsymutil");
            std::string dsymCmd = ShellQuote(dsymutilPath) + " " + ShellQuote(frameworkBinary) + " -o " + ShellQuote(productsDir + "/" + product->name + ".framework.dSYM");
            // Best effort: the consumer script treats the dSYM as optional.
            RunShell(dsymCmd + " > " + ShellQuote(tmpDir + "/dsymutil.log") + " 2>&1");
        }

        artifacts.frameworkPath = frameworkDir;
        artifacts.linkerFlags.push_back("-framework");
        artifacts.linkerFlags.push_back(product->name);
    } else {
        std::string archivePath = productsDir + "/lib" + product->name + ".a";
        std::string cmd = ShellQuote(libtoolPath) + " -static -arch_only " + ShellQuote(arch) + " -o " + ShellQuote(archivePath);
        for (std::string const &object : aggregate.objects) {
            cmd += " " + ShellQuote(object);
        }
        for (std::string const &archive : aggregate.archives) {
            cmd += " " + ShellQuote(archive);
        }
        if (!runLogged("libtool-" + product->name, cmd)) {
            return ext::nullopt;
        }
        artifacts.archivePath = archivePath;
        artifacts.linkerFlags.insert(artifacts.linkerFlags.begin(), archivePath);
    }

    for (std::string const &flag : aggregate.linkerFlags) {
        artifacts.linkerFlags.push_back(flag);
    }
    for (std::string const &lib : aggregate.linkedLibraries) {
        if (!lib.empty()) {
            artifacts.linkerFlags.push_back("-l" + lib);
        }
    }
    for (std::string const &framework : aggregate.linkedFrameworks) {
        if (!framework.empty()) {
            artifacts.linkerFlags.push_back("-framework");
            artifacts.linkerFlags.push_back(framework);
        }
    }

    artifacts.swiftmodulePaths = aggregate.swiftmoduleDirs;
    artifacts.moduleMapPaths = aggregate.moduleMaps;
    AppendUnique(&artifacts.moduleMapPaths, externalModuleMaps);
    artifacts.headerSearchPaths = aggregate.headerSearchPaths;
    if (dynamicProduct) {
        artifacts.headerSearchPaths.push_back(artifacts.frameworkPath + "/Headers");
    }

    return artifacts;
}
