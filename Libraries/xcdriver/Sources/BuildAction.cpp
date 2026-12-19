/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <xcdriver/BuildAction.h>
#include <xcdriver/SPMBuildAction.h>
#include <xcdriver/Action.h>
#include <xcdriver/Options.h>
#include <xcexecution/NinjaExecutor.h>
#include <xcexecution/SimpleExecutor.h>
#include <xcformatter/DefaultFormatter.h>
#include <xcformatter/NullFormatter.h>
#include <builtin/Registry.h>
#include <pbxbuild/DerivedDataHash.h>
#include <libutil/Base.h>
#include <libutil/FSUtil.h>
#include <libutil/Filesystem.h>
#include <plist/Array.h>
#include <plist/Date.h>
#include <plist/Dictionary.h>
#include <plist/Integer.h>
#include <plist/String.h>
#include <plist/Format/Any.h>
#include <plist/Format/XML.h>
#include <process/Context.h>
#include <process/Launcher.h>
#include <process/MemoryContext.h>
#include <process/User.h>

#include <ctime>

#if !_WIN32
#include <limits.h>
#include <stdlib.h>
#include <unistd.h>
#endif

using xcdriver::BuildAction;
using xcdriver::Options;
using libutil::Filesystem;

BuildAction::
BuildAction()
{
}

BuildAction::
~BuildAction()
{
}

static std::shared_ptr<xcformatter::Formatter>
CreateFormatter(ext::optional<std::string> const &formatter)
{
    if (!formatter || *formatter == "default") {
#if _WIN32
        // TODO: Support color output on Windows.
        bool color = false;
#else
        /* Only use color if attached to a terminal. */
        bool color = isatty(fileno(stdout));
#endif

        auto formatter = xcformatter::DefaultFormatter::Create(color);
        return std::static_pointer_cast<xcformatter::Formatter>(formatter);
    } else if (*formatter == "null") {
        auto formatter = xcformatter::NullFormatter::Create();
        return std::static_pointer_cast<xcformatter::Formatter>(formatter);
    }

    return nullptr;
}

static std::unique_ptr<xcexecution::Executor>
CreateExecutor(
    ext::optional<std::string> const &executor,
    std::shared_ptr<xcformatter::Formatter> const &formatter,
    bool dryRun,
    bool generate)
{
    if (!executor || *executor == "ninja") {
        auto executor = xcexecution::NinjaExecutor::Create(formatter, dryRun, generate);
        return libutil::static_unique_pointer_cast<xcexecution::Executor>(std::move(executor));
    } else if (*executor == "simple") {
        auto registry = builtin::Registry::Default();
        auto executor = xcexecution::SimpleExecutor::Create(formatter, dryRun, registry);
        return libutil::static_unique_pointer_cast<xcexecution::Executor>(std::move(executor));
    }

    return nullptr;
}

static bool
VerifySupportedOptions(Options const &options)
{
    if (options.toolchain()) {
        fprintf(stderr, "warning: toolchain option not implemented\n");
    }

    if (options.quiet() || options.verbose() || options.json() || options.hideShellScriptEnvironment()) {
        fprintf(stderr, "warning: output options not implemented\n");
    }

    if (options.destination() || options.destinationTimeout()) {
        fprintf(stderr, "warning: destination option not implemented\n");
    }

    if (options.parallelizeTargets() || options.jobs()) {
        fprintf(stderr, "warning: job control option not implemented\n");
    }

    if (options.enableAddressSanitizer() || options.enableThreadSanitizer() || options.enableCodeCoverage()) {
        fprintf(stderr, "warning: build mode option not implemented\n");
    }

    if (options.derivedDataPath()) {
        fprintf(stderr, "warning: custom derived data path not implemented\n");
    }

    if (options.resultBundlePath()) {
        fprintf(stderr, "warning: result bundle path not implemented\n");
    }

    if (options.xctestrun() || !options.onlyTesting().empty() || !options.skipTesting().empty()) {
        fprintf(stderr, "warning: testing options not implemented\n");
    }

    for (std::string const &action : options.actions()) {
        if (action != "build" && action != "clean" && action != "archive") {
            fprintf(stderr, "warning: non-build action %s not implemented\n", action.c_str());
        }
    }

    return true;
}

/*
 * Implements the `clean` action: removes the project's DerivedData
 * directory (the same <name>-<hash> directory a build would use).
 * Returns false on error (already reported to stderr).
 */
static bool
PerformClean(process::User const *user, process::Context const *processContext, Filesystem *filesystem, Options const &options)
{
    std::string const &workingDirectory = processContext->currentDirectory();

    std::string given;
    if (options.workspace()) {
        given = *options.workspace();
    } else if (options.project()) {
        given = *options.project();
    } else {
        std::vector<std::string> candidates;
        filesystem->readDirectory(workingDirectory, false, [&](std::string const &filename) -> bool {
            std::string extension = libutil::FSUtil::GetFileExtension(filename);
            if (extension == "xcodeproj" || extension == "xcworkspace") {
                candidates.push_back(filename);
            }
            return true;
        });
        if (candidates.size() != 1) {
            fprintf(stderr, "error: %s project or workspace found in %s\n", candidates.empty() ? "no" : "multiple", workingDirectory.c_str());
            return false;
        }
        given = candidates.front();
    }

    std::string absolute = libutil::FSUtil::ResolveRelativePath(given, workingDirectory);
    std::string resolved = filesystem->resolvePath(absolute);
    if (!resolved.empty()) {
        absolute = resolved;
    }

    std::string derivedDataDir;
    if (options.derivedDataPath()) {
        derivedDataDir = libutil::FSUtil::ResolveRelativePath(*options.derivedDataPath(), workingDirectory);
    } else {
        ext::optional<std::string> home = user->userHomeDirectory();
        if (!home) {
            fprintf(stderr, "error: couldn't find user home directory\n");
            return false;
        }
        derivedDataDir = *home + "/Library/Developer/Xcode/DerivedData";
    }

    std::string target = derivedDataDir + "/" + pbxbuild::DerivedDataHash::Create(absolute).derivedDataHash();
    auto type = filesystem->type(target);
    if (type && *type == Filesystem::Type::Directory) {
        if (!filesystem->removeDirectory(target, true)) {
            fprintf(stderr, "error: couldn't remove %s\n", target.c_str());
            return false;
        }
    }

    printf("** CLEAN SUCCEEDED **\n");
    return true;
}

/*
 * Implements the `archive` action: after a successful build, copies the
 * built application from DerivedData into an .xcarchive bundle
 * (<archive>.xcarchive/Products/Applications/<App>.app) and writes the
 * archive Info.plist, matching the layout -exportArchive consumes.
 * The build itself uses the default DerivedData location (the
 * -derivedDataPath override for builds is not wired through the
 * executor yet; `clean` honors it).
 */
static bool
PerformArchive(process::User const *user, Filesystem *filesystem, Options const &options, process::Context const *processContext)
{
    std::string const &workingDirectory = processContext->currentDirectory();

    std::string given;
    if (options.workspace()) {
        given = *options.workspace();
    } else if (options.project()) {
        given = *options.project();
    } else {
        std::vector<std::string> candidates;
        filesystem->readDirectory(workingDirectory, false, [&](std::string const &filename) -> bool {
            std::string extension = libutil::FSUtil::GetFileExtension(filename);
            if (extension == "xcodeproj" || extension == "xcworkspace") {
                candidates.push_back(filename);
            }
            return true;
        });
        if (candidates.size() != 1) {
            fprintf(stderr, "error: %s project or workspace found in %s\n", candidates.empty() ? "no" : "multiple", workingDirectory.c_str());
            return false;
        }
        given = candidates.front();
    }

    std::string absolute = libutil::FSUtil::ResolveRelativePath(given, workingDirectory);
    std::string resolved = filesystem->resolvePath(absolute);
    if (!resolved.empty()) {
        absolute = resolved;
    }

    ext::optional<std::string> home = user->userHomeDirectory();
    if (!home) {
        fprintf(stderr, "error: couldn't find user home directory\n");
        return false;
    }
    std::string derivedDataDir = *home + "/Library/Developer/Xcode/DerivedData/" + pbxbuild::DerivedDataHash::Create(absolute).derivedDataHash();
    std::string productsDir = derivedDataDir + "/Build/Products";

    std::vector<std::string> appPaths;
    filesystem->readDirectory(productsDir, false, [&](std::string const &configDir) -> bool {
        filesystem->readDirectory(productsDir + "/" + configDir, false, [&](std::string const &product) -> bool {
            if (libutil::FSUtil::GetFileExtension(product) == "app") {
                appPaths.push_back(productsDir + "/" + configDir + "/" + product);
            }
            return true;
        });
        return true;
    });
    if (appPaths.empty()) {
        fprintf(stderr, "error: no application product found in '%s' to archive\n", productsDir.c_str());
        return false;
    }
    if (appPaths.size() > 1) {
        std::sort(appPaths.begin(), appPaths.end());
        fprintf(stderr, "warning: multiple application products found; archiving '%s'\n", appPaths.front().c_str());
    }
    std::string appPath = appPaths.front();
    std::string appName = libutil::FSUtil::GetBaseName(appPath);

    std::string archivePath;
    if (options.archivePath()) {
        archivePath = libutil::FSUtil::ResolveRelativePath(*options.archivePath(), workingDirectory);
    } else {
        std::string schemeName = options.scheme().value_or("Archive");
        archivePath = *home + "/Library/Developer/Xcode/Archives/" + schemeName + ".xcarchive";
    }
    if (libutil::FSUtil::GetFileExtension(archivePath) != "xcarchive") {
        archivePath += ".xcarchive";
    }

    std::string applicationsDir = archivePath + "/Products/Applications";
    if (!filesystem->createDirectory(applicationsDir, true) || !filesystem->copyDirectory(appPath, applicationsDir + "/" + appName, true)) {
        fprintf(stderr, "error: unable to copy application into archive '%s'\n", archivePath.c_str());
        return false;
    }

    /* Archive Info.plist describing the archived application. */
    std::string bundleId;
    std::string shortVersion;
    {
        std::vector<uint8_t> contents;
        if (filesystem->read(&contents, appPath + "/Info.plist")) {
            auto parsed = plist::Format::Any::Deserialize(contents);
            if (auto *dict = plist::CastTo<plist::Dictionary>(parsed.first.get())) {
                if (auto *v = dict->value<plist::String>("CFBundleIdentifier")) {
                    bundleId = v->value();
                }
                if (auto *v = dict->value<plist::String>("CFBundleShortVersionString")) {
                    shortVersion = v->value();
                }
            }
        }
    }
    auto properties = plist::Dictionary::New();
    properties->set("ApplicationPath", plist::String::New("Applications/" + appName));
    auto architectures = plist::Array::New();
    architectures->append(plist::String::New("arm64"));
    properties->set("Architectures", std::move(architectures));
    properties->set("CFBundleIdentifier", plist::String::New(bundleId));
    properties->set("CFBundleShortVersionString", plist::String::New(shortVersion));
    properties->set("SigningIdentity", plist::String::New(""));
    properties->set("Team", plist::String::New(""));

    auto root = plist::Dictionary::New();
    root->set("ApplicationProperties", std::move(properties));
    root->set("ArchiveVersion", plist::Integer::New(2));
    root->set("CreationDate", plist::Date::New(static_cast<uint64_t>(std::time(nullptr) - 978307200)));
    root->set("Name", plist::String::New(options.scheme().value_or(appName)));
    root->set("SchemeName", plist::String::New(options.scheme().value_or("")));

    auto serialize = plist::Format::Any::Serialize(root.get(), plist::Format::Any::Create(plist::Format::XML::Create(plist::Format::Encoding::UTF8)));
    if (serialize.first == nullptr || !filesystem->write(*serialize.first, archivePath + "/Info.plist")) {
        fprintf(stderr, "error: unable to write archive Info.plist\n");
        return false;
    }

    printf("** ARCHIVE SUCCEEDED **\n");
    return true;
}

/*
 * Apply the compatibility patches that ship with this installation to the
 * project checkout before the build graph is created: a few third-party pods
 * need small source fixups to compile with the Linux toolchain, and nobody
 * should have to run them by hand. The script is idempotent. Disable with
 * XCBUILD_AUTO_PATCH=0, or point XCBUILD_APPLY_PATCHES at another script.
 */
static void
ApplyCompatibilityPatches(process::Context const *processContext, process::Launcher *processLauncher, Filesystem *filesystem)
{
#if !_WIN32
    if (char const *flag = getenv("XCBUILD_AUTO_PATCH")) {
        std::string value = flag;
        if (value == "0" || value == "NO" || value == "no" || value == "FALSE" || value == "false") {
            return;
        }
    }

    std::string const &workingDirectory = processContext->currentDirectory();

    /*
     * The patches apply to the project checkout, but builds usually run from
     * its ios/ directory: walk up (bounded) to the directory holding
     * node_modules.
     */
    std::string projectRoot = workingDirectory;
    {
        std::string directory = workingDirectory;
        for (int depth = 0; depth < 4; depth++) {
            if (filesystem->exists(directory + "/node_modules")) {
                projectRoot = directory;
                break;
            }
            std::string parent = libutil::FSUtil::GetDirectoryName(directory);
            if (parent.empty() || parent == directory) {
                break;
            }
            directory = parent;
        }
    }

    std::string script;

    if (char const *overridePath = getenv("XCBUILD_APPLY_PATCHES")) {
        std::string candidate = libutil::FSUtil::ResolveRelativePath(overridePath, workingDirectory);
        if (filesystem->exists(candidate)) {
            script = candidate;
        }
    }

    if (script.empty()) {
        std::string executable = libutil::FSUtil::ResolveRelativePath(processContext->executablePath(), workingDirectory);
        char resolved[PATH_MAX];
        if (realpath(executable.c_str(), resolved) != nullptr) {
            executable = resolved;
        }
        std::string executableDirectory = libutil::FSUtil::GetDirectoryName(executable);
        std::string prefix = libutil::FSUtil::GetDirectoryName(executableDirectory);

        /* Installed layout (<prefix>/libexec/xcbuild) and repo layout
         * (<repo>/build/xcbuild). */
        std::vector<std::string> candidates = {
            prefix + "/share/xcbuild/scripts/apply-patches.sh",
            prefix + "/scripts/apply-patches.sh",
            executableDirectory + "/../scripts/apply-patches.sh",
        };
        for (std::string const &candidate : candidates) {
            if (filesystem->exists(candidate)) {
                script = candidate;
                break;
            }
        }
    }

    if (script.empty()) {
        return;
    }

    process::MemoryContext context(
        "/bin/bash",
        workingDirectory,
        { script, projectRoot },
        processContext->environmentVariables());
    ext::optional<int> exitCode = processLauncher->launch(filesystem, &context);
    if (!exitCode || *exitCode != 0) {
        fprintf(stderr, "warning: compatibility patches did not apply cleanly (set XCBUILD_AUTO_PATCH=0 to skip)\n");
    }
#endif
}

int BuildAction::
Run(process::User const *user, process::Context const *processContext, process::Launcher *processLauncher, Filesystem *filesystem, Options const &options)
{
    // TODO(grp): Implement these options.
    if (!VerifySupportedOptions(options)) {
        return -1;
    }

    /* Verify the build options are not conflicting or invalid. */
    if (!Action::VerifyBuildActions(options.actions())) {
        return -1;
    }

    /*
     * SwiftPM packages invoked from their own directory (no project or
     * workspace) are built by SPMBuildAction instead of the pbxproj
     * executor. Pod script phases such as ExpoModulesJSI's
     * build-xcframework.sh rely on this.
     */
    if (SPMBuildAction::IsSPMBuild(filesystem, options, processContext)) {
        int result = SPMBuildAction::Run(user, processContext, processLauncher, filesystem, options);
        return result == 0 ? 0 : 1;
    }

    /*
     * Keep third-party pods buildable with this toolchain without manual
     * steps (see ApplyCompatibilityPatches).
     */
    ApplyCompatibilityPatches(processContext, processLauncher, filesystem);

    /*
     * Handle the `clean` action before building: remove the project's
     * DerivedData directory. A trailing `build` action (filtered out of
     * the parameters in Action::CreateParameters) proceeds below.
     */
    bool hasClean = false;
    bool hasOtherAction = false;
    for (std::string const &action : options.actions()) {
        if (action == "clean") {
            hasClean = true;
        } else {
            hasOtherAction = true;
        }
    }
    if (hasClean) {
        if (!PerformClean(user, processContext, filesystem, options)) {
            return -1;
        }
        if (!hasOtherAction) {
            return 0;
        }
    }

    /*
     * Create the formatter to format the build log.
     */
    std::shared_ptr<xcformatter::Formatter> formatter = CreateFormatter(options.formatter());
    if (formatter == nullptr) {
        fprintf(stderr, "error: unknown formatter '%s'\n", options.formatter()->c_str());
        return -1;
    }

    /*
     * Create the executor used to perform the build.
     */
    std::unique_ptr<xcexecution::Executor> executor = CreateExecutor(options.executor(), formatter, options.dryRun(), options.generate());
    if (executor == nullptr) {
        fprintf(stderr, "error: unknown executor '%s'\n", options.executor()->c_str());
        return -1;
    }

    /*
     * Use the default build environment. We don't need anything custom here.
     */
    ext::optional<pbxbuild::Build::Environment> buildEnvironment = pbxbuild::Build::Environment::Default(user, processContext, filesystem);
    if (!buildEnvironment) {
        fprintf(stderr, "error: couldn't create build environment\n");
        return -1;
    }

    /* The build settings passed in on the command line override all others. */
    std::vector<pbxsetting::Level> overrideLevels = Action::CreateOverrideLevels(
        processContext,
        filesystem,
        buildEnvironment->baseEnvironment(),
        options,
        processContext->currentDirectory());

    /*
     * Create the build parameters. The executor uses this to load a workspace and create a
     * build context, but is not required to when the parameters haven't changed from a cache.
     */
    xcexecution::Parameters parameters = Action::CreateParameters(options, overrideLevels);

    /*
     * Perform the build!
     */
    bool success = executor->build(user, processContext, processLauncher, filesystem, *buildEnvironment, parameters);
    if (!success) {
        return 1;
    }

    /* The `archive` action additionally packages products into an
     * .xcarchive bundle consumable by -exportArchive. */
    for (std::string const &action : options.actions()) {
        if (action == "archive") {
            if (!PerformArchive(user, filesystem, options, processContext)) {
                return 1;
            }
        }
    }

    return 0;
}
