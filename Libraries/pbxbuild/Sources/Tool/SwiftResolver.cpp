/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <pbxbuild/Tool/SwiftResolver.h>
#include <pbxbuild/Tool/CompilerCommon.h>
#include <pbxbuild/Tool/Environment.h>
#include <pbxbuild/Tool/OptionsResult.h>
#include <pbxbuild/Tool/Tokens.h>
#include <pbxbuild/Tool/Context.h>
#include <pbxsetting/Environment.h>
#include <pbxsetting/Type.h>
#include <xcsdk/SDK/Platform.h>
#include <xcsdk/SDK/Target.h>
#include <plist/Dictionary.h>
#include <plist/String.h>
#include <plist/Format/JSON.h>
#include <libutil/Filesystem.h>
#include <libutil/FSUtil.h>

#include <algorithm>
#include <cstdlib>

namespace Tool = pbxbuild::Tool;
using libutil::Filesystem;
using libutil::FSUtil;

Tool::SwiftResolver::
SwiftResolver(pbxspec::PBX::Compiler::shared_ptr const &compiler) :
    _compiler(compiler)
{
}

static std::string
SwiftLibraryPath(pbxsetting::Environment const &environment, xcsdk::SDK::Target::shared_ptr const &sdk, std::vector<xcsdk::SDK::Toolchain::shared_ptr> const &toolchains)
{
    std::string path = environment.resolve("SWIFT_LIBRARY_PATH");
    if (!path.empty()) {
        return path;
    }

    /* What platform and library to search for. */
    std::string const &platformName = sdk->platform()->name();
    std::string swiftLibraryName = environment.resolve("SWIFT_STDLIB");

    // TODO(grp): Use a static Swift runtime if appropriate.
    std::string swiftLibraryDirectory = "swift";
    std::string swiftLibrarySuffix = ".dylib";

    /* Look in the toolchains for Swift libraries. */
    std::vector<std::string> swiftLibraryPaths = {
        swiftLibraryDirectory + "/" + platformName + "/" + "lib" + swiftLibraryName + swiftLibrarySuffix,
        swiftLibraryDirectory + "/" +                      "lib" + swiftLibraryName + swiftLibrarySuffix,
                                                           "lib" + swiftLibraryName + swiftLibrarySuffix,
    };

    for (xcsdk::SDK::Toolchain::shared_ptr const &toolchain : toolchains) {
        for (std::string const &subpath : swiftLibraryPaths) {
            /* The Swift library paths are relative to /usr/lib in the toolchain. */
            std::string path = toolchain->path() + "/" + "usr" + "/" + "lib" + "/" + subpath;

            /* If the Swift library exists, return the directory containing it. */
            if (Filesystem::GetDefaultUNSAFE()->exists(path)) {
                return FSUtil::GetDirectoryName(path);
            }
        }
    }

    /* Not found. */
    return std::string();
}

static std::string
SwiftDocPath(std::string const &moduleName, std::string const &modulePath)
{
    /* The .swiftdoc is output alongside the .swiftmodule. */
    return FSUtil::GetDirectoryName(modulePath) + "/" + moduleName + ".swiftdoc";
}

static void
AppendOutputs(
    std::vector<std::string> *args,
    std::vector<std::string> *outputs,
    std::vector<Tool::Invocation::DependencyInfo> *dependencyInfo,
    std::vector<Tool::AuxiliaryFile> *auxiliaryFiles,
    std::string const &outputDirectory,
    std::string const &moduleName,
    std::string const &modulePath,
    std::vector<Tool::Input> const &inputs,
    bool includeBitcode)
{
    std::unique_ptr<plist::Dictionary> outputInfo = plist::Dictionary::New();

    /* Top-level outputs for the entire module. */
    std::string moduleDependencies = outputDirectory + "/" + moduleName + "-master.swiftdeps";

    std::unique_ptr<plist::Dictionary> module = plist::Dictionary::New();
    module->set("swift-dependencies", plist::String::New(moduleDependencies));
    outputInfo->set("", std::move(module));

    for (Tool::Input const &input : inputs) {
        std::string name = FSUtil::GetBaseNameWithoutExtension(input.path());

        /* Add input argument. */
        args->push_back(input.path());

        /* All of the outputs for each file. */
        std::string swiftModule       = outputDirectory + "/" + name + "~partial.swiftmodule";
        std::string object            = outputDirectory + "/" + name + ".o";
        std::string llvmbc            = outputDirectory + "/" + name + ".bc";
        std::string diagnostics       = outputDirectory + "/" + name + ".dia";
        std::string dependencies      = outputDirectory + "/" + name + ".d";
        std::string swiftDependencies = outputDirectory + "/" + name + ".swiftdeps";

        /* All are outputs of the Swift invocation. */
        outputs->push_back(object);
        outputs->push_back(swiftModule);
        if (includeBitcode) {
            outputs->push_back(llvmbc);
        }
        if (false) {
            /* Diagnostics are not always output. */
            outputs->push_back(diagnostics);
        }
        outputs->push_back(dependencies);
        outputs->push_back(swiftDependencies);

        /* Add dependency info for output. */
        auto info = Tool::Invocation::DependencyInfo(dependency::DependencyInfoFormat::Makefile, dependencies);
        dependencyInfo->push_back(info);

        /* Create output map for this file */
        std::unique_ptr<plist::Dictionary> dict = plist::Dictionary::New();
        dict->set("swiftmodule", plist::String::New(swiftModule));
        dict->set("object", plist::String::New(object));
        if (includeBitcode) {
            dict->set("llvm-bc", plist::String::New(llvmbc));
        }
        dict->set("diagnostics", plist::String::New(diagnostics));
        dict->set("dependencies", plist::String::New(dependencies));
        dict->set("swift-dependencies", plist::String::New(swiftDependencies));
        outputInfo->set(input.path(), std::move(dict));
    }

    /* Serialize output map as JSON. */
    auto serialized = plist::Format::JSON::Serialize(outputInfo.get(), plist::Format::JSON::Create());
    if (!serialized.first) {
        fprintf(stderr, "error: %s\n", serialized.second.c_str());
    } else {
        /* Write output map as an auxiliary file. */
        std::string outputInfoPath = outputDirectory + "/" + moduleName + "-OutputFileMap.json";
        auto outputInfoFile = Tool::AuxiliaryFile::Data(outputInfoPath, *serialized.first);
        auxiliaryFiles->push_back(outputInfoFile);

        /* Add output info to the arguments. */
        args->push_back("-output-file-map");
        args->push_back(outputInfoPath);
    }

    /* Tell Swift to output various files. Paths are provided in the output map. */
    args->push_back("-parseable-output");
    args->push_back("-serialize-diagnostics");
    args->push_back("-emit-dependencies");

    /* Emit the resulting module. */
    args->push_back("-emit-module");
    args->push_back("-emit-module-path");
    args->push_back(modulePath);

    /* The module is an output. */
    outputs->push_back(modulePath);
    outputs->push_back(SwiftDocPath(moduleName, modulePath));
}

static void
AppendPathFlags(std::vector<std::string> *args, pbxsetting::Environment const &environment)
{
    /* Note: Swift paths are passed un-concatenated as two arguments. */

    std::vector<std::string> specialIncludes = { environment.resolve("BUILT_PRODUCTS_DIR") };
    Tool::CompilerCommon::AppendCompoundFlags(args, "-I", false, specialIncludes);

    std::vector<std::string> includes = pbxsetting::Type::ParseList(environment.resolve("SWIFT_INCLUDE_PATHS"));
    Tool::CompilerCommon::AppendCompoundFlags(args, "-I", false, includes);

    std::vector<std::string> specialFrameworks = { environment.resolve("BUILT_PRODUCTS_DIR") };
    Tool::CompilerCommon::AppendCompoundFlags(args, "-F", false, specialFrameworks);

    std::vector<std::string> frameworks = pbxsetting::Type::ParseList(environment.resolve("FRAMEWORK_SEARCH_PATHS"));
    Tool::CompilerCommon::AppendCompoundFlags(args, "-F", false, frameworks);
}

static void
AppendCcFlags(std::vector<std::string> *args, pbxsetting::Environment const &environment, Tool::SearchPaths const &searchPaths, Tool::HeadermapInfo const &headermapInfo)
{
    std::vector<std::string> arguments;

    /* Add include paths. */
    Tool::CompilerCommon::AppendIncludePathFlags(&arguments, environment, searchPaths, headermapInfo);

    /* Add definitions. */
    std::vector<std::string> definitions = pbxsetting::Type::ParseList(environment.resolve("GCC_PREPROCESSOR_DEFINITIONS"));
    Tool::CompilerCommon::AppendCompoundFlags(&arguments, "-D", true, definitions);

    /* Add flags prefixed with -Xcc. */
    for (std::string const &arg : arguments) {
        args->push_back("-Xcc");
        args->push_back(arg);
    }
}

static void
AppendOtherSwiftFlags(std::vector<std::string> *args, pbxsetting::Environment const &environment)
{
    /*
     * Forward OTHER_SWIFT_FLAGS verbatim (quote-aware tokenization), as
     * Xcode does: CocoaPods targets rely on it for module map
     * registrations, conditional compilation, and macro plugin loading.
     */
    std::vector<std::string> flags = pbxsetting::Type::ParseList(environment.resolve("OTHER_SWIFT_FLAGS"));
    args->insert(args->end(), flags.begin(), flags.end());
}

static void
AppendCxxInteropFlags(std::vector<std::string> *args, pbxsetting::Environment const &environment, std::vector<Tool::Input> const &inputs, std::string const &workingDirectory)
{
    /*
     * C++ interoperability is intentionally NOT enabled here. Xcode
     * does not turn it on from CLANG_CXX_LANGUAGE_STANDARD alone, and
     * enabling it for every pod breaks downstream consumers (their
     * importer then parses the C++ sections of generated Swift
     * headers, which the open-source compiler emits with _impl
     * classes referenced before declaration). Targets that truly
     * need it (their Swift code uses C++ types from an imported
     * module, e.g. ExpoModulesCore via ExpoModulesJSI_Cxx) are
     * handled by the toolchain shim, which retries the compile
     * with formal interoperability when the plain compile fails
     * with "missing required module" / "requires feature
     * 'cplusplus'". Targets whose flags already select an
     * interoperability mode keep it untouched (handled by the
     * existing-token check in the shim retry predicate).
     */
    (void)args;
    (void)environment;
    (void)inputs;
    (void)workingDirectory;
}

static void
AppendObjcHeader(
    std::vector<std::string> *args,
    std::vector<std::string> *outputs,
    pbxsetting::Environment const &environment,
    std::string const &outputDirectory,
    std::string const &headerName,
    std::string const &headerPath)
{
    /* Output the generated header. */
    outputs->push_back(headerPath);

    args->push_back("-emit-objc-header");
    args->push_back("-emit-objc-header-path");
    args->push_back(headerPath);

    /* Load the bridging header. */
    std::string bridgingHeader = environment.resolve("SWIFT_OBJC_BRIDGING_HEADER");
    if (!bridgingHeader.empty()) {
        args->push_back("-import-objc-header");
        args->push_back(bridgingHeader);
    }
}

static void
AppendUnderlyingModule(
    std::vector<std::string> *args,
    std::vector<Tool::AuxiliaryFile> *auxiliaryFiles,
    Tool::Context const *toolContext,
    pbxsetting::Environment const &environment,
    std::vector<Tool::Input> const &inputs,
    std::string const &headerName)
{
    /* No module map means no underlying module to import. */
    ext::optional<Tool::ModuleMapInfo::Entry> const &moduleMap = toolContext->moduleMapInfo().moduleMap();
    if (!moduleMap) {
        return;
    }

    /*
     * Create a module map to import the underlying module. However, exclude the Swift-generated
     * header here, to avoid having this module try and import its own generated Objective-C structures.
     */
    std::string moduleName = environment.resolve("PRODUCT_MODULE_NAME");

    /*
     * Read the module map contents so the intermediate copy can be adjusted:
     * a `framework module` outside a `.framework` layout cannot resolve its
     * umbrella header with clang 21, so demote it to a plain module in the
     * intermediate copy only (the installed module map keeps its form).
     */
    std::string moduleMapContents;
    {
        Tool::AuxiliaryFile::Chunk const &chunk = moduleMap->contents();
        if (chunk.type() == Tool::AuxiliaryFile::Chunk::Type::Data && chunk.data()) {
            moduleMapContents.assign(chunk.data()->begin(), chunk.data()->end());
        } else if (chunk.type() == Tool::AuxiliaryFile::Chunk::Type::File && chunk.file()) {
            std::vector<uint8_t> bytes;
            if (Filesystem::GetDefaultUNSAFE()->read(&bytes, *chunk.file())) {
                moduleMapContents.assign(bytes.begin(), bytes.end());
            }
        }
    }
    bool strippedFrameworkKeyword = false;
    std::string::size_type searchFrom = 0;
    while (searchFrom < moduleMapContents.size()) {
        std::string::size_type at = moduleMapContents.find("framework module ", searchFrom);
        if (at == std::string::npos) {
            break;
        }
        if (at == 0 || moduleMapContents[at - 1] == '\n') {
            moduleMapContents.erase(at, 10);
            strippedFrameworkKeyword = true;
        } else {
            searchFrom = at + 17;
        }
    }

    std::string unextendedModuleMap = "\n";
    unextendedModuleMap += "module " + moduleName + ".__Swift {\n";
    unextendedModuleMap += "  exclude header \"" + headerName + "\"\n";
    unextendedModuleMap += "}\n";

    auto unextendedModuleMapData = std::vector<uint8_t>(unextendedModuleMap.begin(), unextendedModuleMap.end());
    auto unextendedModuleMapChunk = Tool::AuxiliaryFile::Chunk::Data(unextendedModuleMapData);

    std::string unextendedModuleMapPath = environment.resolve("TARGET_TEMP_DIR") + "/" + "unextended-module.modulemap";
    std::vector<Tool::AuxiliaryFile::Chunk> unextendedChunks;
    if (!moduleMapContents.empty()) {
        auto moduleMapData = std::vector<uint8_t>(moduleMapContents.begin(), moduleMapContents.end());
        unextendedChunks.push_back(Tool::AuxiliaryFile::Chunk::Data(moduleMapData));
    } else {
        unextendedChunks.push_back(moduleMap->contents());
    }
    unextendedChunks.push_back(unextendedModuleMapChunk);
    auto unextendedModuleMapFile = Tool::AuxiliaryFile(unextendedModuleMapPath, unextendedChunks);
    auxiliaryFiles->push_back(unextendedModuleMapFile);


    /*
     * Create a VFS overlay to load the above module map. This replaces the module map in the product,
     * which does not contain the extra Swift rule, and may not even exist yet (depending on ordering).
     */
    std::string unextendedModuleOverlayPath = environment.resolve("TARGET_TEMP_DIR") + "/" + "unextended-module-overlay.yaml";

    std::string unextendedModuleOverlay;
    unextendedModuleOverlay += "{\n";
    unextendedModuleOverlay += "  'version': 0,\n";
    unextendedModuleOverlay += "  'case-sensitive': 'false',\n";
    unextendedModuleOverlay += "  'roots': [{\n";
    unextendedModuleOverlay += "    'type': 'directory',\n";
    unextendedModuleOverlay += "    'name': '" + FSUtil::GetDirectoryName(moduleMap->finalPath()) + "',\n";
    unextendedModuleOverlay += "    'contents': [{\n";
    unextendedModuleOverlay += "      'type': 'file',\n";
    unextendedModuleOverlay += "      'name': '" + FSUtil::GetBaseName(moduleMap->finalPath()) + "',\n";
    unextendedModuleOverlay += "      'external-contents': '" + unextendedModuleMapPath + "',\n";
    /*
     * Files under an overlaid directory are only visible through the overlay,
     * so map the umbrella header copy (placed in TARGET_TEMP_DIR below) into
     * the virtual module map directory as well.
     */
    {
        std::string marker = "umbrella header \"";
        std::string::size_type at = moduleMapContents.find(marker);
        if (at != std::string::npos) {
            std::string::size_type begin = at + marker.size();
            std::string::size_type end = moduleMapContents.find('"', begin);
            if (end != std::string::npos) {
                std::string umbrellaName = moduleMapContents.substr(begin, end - begin);
                if (!umbrellaName.empty()) {
                    unextendedModuleOverlay += "    },{\n";
                    unextendedModuleOverlay += "      'type': 'file',\n";
                    unextendedModuleOverlay += "      'name': '" + umbrellaName + "',\n";
                    unextendedModuleOverlay += "      'external-contents': '" + environment.resolve("TARGET_TEMP_DIR") + "/" + umbrellaName + "',\n";
                }
            }
        }
    }
    unextendedModuleOverlay += "    }]\n";
    unextendedModuleOverlay += "  }]\n";
    unextendedModuleOverlay += "}\n";

    auto unextendedModuleOverlayData = std::vector<uint8_t>(unextendedModuleOverlay.begin(), unextendedModuleOverlay.end());
    auto unextendedModuleOverlayFile = Tool::AuxiliaryFile::Data(unextendedModuleOverlayPath, unextendedModuleOverlayData);
    auxiliaryFiles->push_back(unextendedModuleOverlayFile);

    /*
     * Add flags to import the underlying module.
     */
    args->push_back("-import-underlying-module");
    args->push_back("-Xcc");
    args->push_back("-ivfsoverlay");
    args->push_back("-Xcc");
    args->push_back(unextendedModuleOverlayPath);

    /*
     * The overlay alone is not reliably picked up by the Clang
     * importer in swiftc (the virtual module map lives in a products
     * directory that may not be on any search path; this produced
     * "underlying Objective-C module '<name>' not found" for Swift
     * pods such as expo-dev-menu-interface). Put TARGET_TEMP_DIR on
     * the header search path so the importer discovers the module
     * map there by search (explicit -fmodule-map-file causes
     * "redefinition of module" when the importer also finds the
     * same module via the regular search paths).
     */
    args->push_back("-Xcc");
    args->push_back("-I" + environment.resolve("TARGET_TEMP_DIR"));

    /*
     * The importer resolves the umbrella header relative to the
     * module map's directory first. The generated module map lives in
     * TARGET_TEMP_DIR, where the umbrella header does not exist yet,
     * so copy it next to the module map as an auxiliary file. The
     * umbrella is located next to the source module map (when the
     * target uses an input MODULEMAP_FILE) or via HEADER_SEARCH_PATHS.
     */
    {
        std::string contents;
        ext::optional<std::string> sourceModuleMapPath;
        Tool::AuxiliaryFile::Chunk const &chunk = moduleMap->contents();
        if (chunk.type() == Tool::AuxiliaryFile::Chunk::Type::Data && chunk.data()) {
            contents.assign(chunk.data()->begin(), chunk.data()->end());
        } else if (chunk.type() == Tool::AuxiliaryFile::Chunk::Type::File && chunk.file()) {
            sourceModuleMapPath = *chunk.file();
            std::vector<uint8_t> bytes;
            if (Filesystem::GetDefaultUNSAFE()->read(&bytes, *chunk.file())) {
                contents.assign(bytes.begin(), bytes.end());
            }
        }

        std::string umbrellaHeaderName;
        {
            std::string marker = "umbrella header \"";
            std::string::size_type at = contents.find(marker);
            if (at != std::string::npos) {
                std::string::size_type begin = at + marker.size();
                std::string::size_type end = contents.find('"', begin);
                if (end != std::string::npos) {
                    umbrellaHeaderName = contents.substr(begin, end - begin);
                }
            }
        }

        if (!umbrellaHeaderName.empty()) {
            std::vector<std::string> candidateDirs;
            if (sourceModuleMapPath) {
                candidateDirs.push_back(FSUtil::GetDirectoryName(*sourceModuleMapPath));
            }
            std::string intermediateDir = FSUtil::GetDirectoryName(moduleMap->intermediatePath());
            candidateDirs.push_back(intermediateDir);
            /*
             * Earlier phases may already have resolved the umbrella header as
             * an input (the Headers phase copies it into the product later in
             * the build). Its source path exists now, so copy from there.
             * Never use the product copies as sources: they are produced by
             * invocations ordered after the auxiliary files written here.
             */
            for (Tool::Invocation const &invocation : toolContext->invocations()) {
                for (std::string const &invocationInput : invocation.inputs()) {
                    if (FSUtil::GetBaseName(invocationInput) == umbrellaHeaderName) {
                        std::string directory = FSUtil::GetDirectoryName(invocationInput);
                        if (std::find(candidateDirs.begin(), candidateDirs.end(), directory) == candidateDirs.end()) {
                            candidateDirs.push_back(directory);
                        }
                    }
                }
            }
            for (std::string const &dir : pbxsetting::Type::ParseList(environment.resolve("HEADER_SEARCH_PATHS"))) {
                candidateDirs.push_back(dir);
            }
            std::string targetBuildDirectory = environment.resolve("TARGET_BUILD_DIR");
            /*
             * Source directories of this target's own inputs: the umbrella
             * header usually sits beside the Swift sources (e.g.
             * Capacitor.h next to CapacitorBridge.swift), and unlike the
             * product Headers directory it exists at resolve time.
             */
            for (Tool::Input const &input : inputs) {
                std::string directory = FSUtil::GetDirectoryName(input.path());
                if (std::find(candidateDirs.begin(), candidateDirs.end(), directory) == candidateDirs.end()) {
                    candidateDirs.push_back(directory);
                }
            }
            std::string umbrellaPath = environment.resolve("TARGET_TEMP_DIR") + "/" + umbrellaHeaderName;
            std::string derivedUmbrellaPath = environment.resolve("TARGET_TEMP_DIR") + "/DerivedSources/" + umbrellaHeaderName;
            std::string foundUmbrella;
            for (std::string const &dir : candidateDirs) {
                std::vector<std::string> candidates = {
                    dir + "/" + umbrellaHeaderName,
                    dir + "/" + moduleName + "/" + umbrellaHeaderName,
                };
                for (std::string const &candidate : candidates) {
                    if (Filesystem::GetDefaultUNSAFE()->exists(candidate)) {
                        foundUmbrella = candidate;
                        break;
                    }
                }
                if (!foundUmbrella.empty()) {
                    break;
                }
            }

            /* A stale copy from an earlier build is not a source. */
            if (foundUmbrella == umbrellaPath || foundUmbrella == derivedUmbrellaPath) {
                foundUmbrella.clear();
            }

            if (!foundUmbrella.empty()) {
                auxiliaryFiles->push_back(Tool::AuxiliaryFile::File(umbrellaPath, foundUmbrella));
                auxiliaryFiles->push_back(Tool::AuxiliaryFile::File(derivedUmbrellaPath, foundUmbrella));

                /*
                 * The importer also loads the module map through the VFS
                 * overlay, whose virtual location is the final module map
                 * directory; umbrella lookup is relative to that directory,
                 * so place a copy there too (e.g.
                 * Capacitor.framework/Modules/Capacitor.h).
                 */
                std::string finalUmbrellaPath = FSUtil::GetDirectoryName(moduleMap->finalPath()) + "/" + umbrellaHeaderName;
                if (finalUmbrellaPath != umbrellaPath) {
                    /*
                     * The Swift classes of the module live in
                     * <Module>-Swift.h, which the module map does not
                     * declare. Include it from the umbrella when it
                     * exists: at the pod's own Swift compile time it does
                     * not exist yet (a missing header would fail the
                     * module), while consumers compile later, when it has
                     * been generated.
                     */
                    std::string swiftHeaderName = moduleName + "-Swift.h";
                    std::string include = "\n#if __has_include(\"" + swiftHeaderName + "\")\n#import \"" + swiftHeaderName + "\"\n#endif\n";
                    auxiliaryFiles->push_back(Tool::AuxiliaryFile(finalUmbrellaPath, {
                        Tool::AuxiliaryFile::Chunk::File(foundUmbrella),
                        Tool::AuxiliaryFile::Chunk::Data(std::vector<uint8_t>(include.begin(), include.end())),
                    }));
                }
            } else {
                fprintf(stderr, "warning: umbrella header '%s' for underlying module '%s' not found near module map\n", umbrellaHeaderName.c_str(), moduleName.c_str());
            }

            /*
             * The importer also finds the intermediate module map by search
             * (`-I<TARGET_TEMP_DIR>` below), where the `framework module` form
             * cannot resolve its umbrella outside a `.framework` layout. Place
             * the plain-module form in DerivedSources instead (earlier in the
             * search order), leaving the intermediate and installed module
             * maps untouched so framework consumers still see the
             * `framework module` form.
             */
            if (strippedFrameworkKeyword) {
                auto derivedData = std::vector<uint8_t>(moduleMapContents.begin(), moduleMapContents.end());
                auxiliaryFiles->push_back(Tool::AuxiliaryFile(environment.resolve("TARGET_TEMP_DIR") + "/DerivedSources/module.modulemap", { Tool::AuxiliaryFile::Chunk::Data(derivedData) }));
            }
        }
    }
}

void Tool::SwiftResolver::
resolve(
    Tool::Context *toolContext,
    pbxsetting::Environment const &baseEnvironment,
    std::vector<Tool::Input> const &inputs,
    std::string const &outputDirectory) const
{
    /*
     * Resolve the tool options.
     */
    Tool::Environment toolEnvironment = Tool::Environment::Create(_compiler, baseEnvironment, toolContext->workingDirectory(), inputs);
    Tool::OptionsResult options = Tool::OptionsResult::Create(toolEnvironment, toolContext->workingDirectory(), nullptr);
    Tool::Tokens::ToolExpansions tokens = Tool::Tokens::ExpandTool(toolEnvironment, options);

    pbxsetting::Environment const &environment = toolEnvironment.environment();

    /*
     * Empty result appended to below.
     */
    std::vector<std::string> outputs;
    std::vector<Tool::Invocation::DependencyInfo> dependencyInfo;
    std::vector<Tool::AuxiliaryFile> auxiliaryFiles;
    std::vector<std::string> arguments = tokens.arguments();

    /*
     * Append standard Swift flags.
     */
    AppendPathFlags(&arguments, environment);

    /* Compile as a library if no main.swift. */
    bool hasMain = false;
    for (Tool::Input const &input : inputs) {
        if (FSUtil::GetBaseName(input.path()) == "main.swift") {
            hasMain = true;
            break;
        }
    }
    if (!hasMain) {
        /* The specification will already pass this flag if SWIFT_LIBRARIES_ONLY is YES. */
        if (!pbxsetting::Type::ParseBoolean(environment.resolve("SWIFT_LIBRARIES_ONLY"))) {
            arguments.push_back("-parse-as-library");
        }
    }

    /* Compile object files. */
    arguments.push_back("-c");

    /*
     * Determine the compilation mode. Whole-module compilation emits a single
     * object and dependency file for the entire module instead of per-file
     * outputs, so it must be modeled differently below.
     */
    char const *wholeModuleEnv = getenv("XCBUILD_SWIFT_WHOLE_MODULE");
    bool wholeModuleOptimization =
        pbxsetting::Type::ParseBoolean(environment.resolve("SWIFT_WHOLE_MODULE_OPTIMIZATION")) ||
        environment.resolve("SWIFT_OPTIMIZATION_LEVEL") == "-Owholemodule" ||
        environment.resolve("SWIFT_COMPILATION_MODE") == "wholemodule" ||
        (wholeModuleEnv != nullptr && std::string(wholeModuleEnv) == "all");

    /* Enable parallelization. */
    if (!wholeModuleOptimization) {
        // TODO(grp): Get the number of parallel build tasks here.
        arguments.push_back("-j8");
    }

    /*
     * Add inputs and outputs to the invocation.
     */
    std::string moduleName = environment.resolve("SWIFT_MODULE_NAME");
    std::string modulePath = outputDirectory + "/" + moduleName + ".swiftmodule";
    bool includeBitcode = pbxsetting::Type::ParseBoolean(environment.resolve("ENABLE_BITCODE"));
    if (wholeModuleOptimization) {
        /*
         * Whole-module mode ignores the per-file output map: the compiler
         * emits one object and one dependency file for the module. Name the
         * object explicitly so it lands in the intermediates directory
         * instead of the working directory.
         */
        /*
         * Name the object after the module with a suffix, not the bare
         * module name: <Module>.o collides with the per-file object of a
         * source file with the same base name (e.g. EXDevLauncher.m next to
         * the EXDevLauncher Swift module), and two commands writing one path
         * break the build graph. The depfile is always <Module>.d - the
         * Swift driver names it after the module, not the -o path.
         */
        std::string object = outputDirectory + "/" + moduleName + "-swift.o";
        std::string dependencies = outputDirectory + "/" + moduleName + ".d";

        for (Tool::Input const &input : inputs) {
            arguments.push_back(input.path());
        }
        arguments.push_back("-o");
        arguments.push_back(object);

        arguments.push_back("-parseable-output");
        arguments.push_back("-serialize-diagnostics");
        arguments.push_back("-emit-dependencies");

        arguments.push_back("-emit-module");
        arguments.push_back("-emit-module-path");
        arguments.push_back(modulePath);

        outputs.push_back(object);
        outputs.push_back(dependencies);
        outputs.push_back(modulePath);
        outputs.push_back(SwiftDocPath(moduleName, modulePath));

        dependencyInfo.push_back(Tool::Invocation::DependencyInfo(dependency::DependencyInfoFormat::Makefile, dependencies));
    } else {
        AppendOutputs(&arguments, &outputs, &dependencyInfo, &auxiliaryFiles, outputDirectory, moduleName, modulePath, inputs, includeBitcode);
    }

    /*
     * Add flags for interacting with Objective-C code.
     */
    AppendCcFlags(&arguments, environment, toolContext->searchPaths(), toolContext->headermapInfo());

    /*
     * Add the Objective-C bridging headers.
     */
    std::string headerName = environment.resolve("SWIFT_OBJC_INTERFACE_HEADER_NAME");
    std::string headerPath = outputDirectory + "/" + headerName;
    AppendObjcHeader(&arguments, &outputs, environment, outputDirectory, headerName, headerPath);

    /*
     * Automatically import the underlying Objective-C module if available.
     */
    AppendUnderlyingModule(&arguments, &auxiliaryFiles, toolContext, environment, inputs, headerName);

    /* Append target-specific Swift and C++ interop flags. */
    AppendOtherSwiftFlags(&arguments, environment);
    AppendCxxInteropFlags(&arguments, environment, inputs, toolContext->workingDirectory());

    /*
     * Normalize the compilation mode flags after all user flags are in:
     * batch and whole-module are mutually exclusive, and the whole-module
     * object layout above requires the driver to actually run in that mode.
     */
    if (wholeModuleOptimization) {
        arguments.erase(std::remove(arguments.begin(), arguments.end(), "-enable-batch-mode"), arguments.end());
        if (std::find(arguments.begin(), arguments.end(), "-whole-module-optimization") == arguments.end()) {
            arguments.push_back("-whole-module-optimization");
        }
    }

    /* Compiler working directory. */
    arguments.push_back("-Xcc");
    arguments.push_back("-working-directory" + toolContext->workingDirectory());

    /* Log message for the outer compile step. */
    std::string logMessage = "CompileSwiftSources " + environment.resolve("variant") + " " + environment.resolve("arch") + " " + _compiler->identifier();

    /*
     * Add the invocation.
     */
    Tool::Invocation invocation;
    invocation.executable() = Tool::Invocation::Executable::Determine(tokens.executable());
    invocation.arguments() = arguments;
    invocation.environment() = options.environment();
    invocation.workingDirectory() = toolContext->workingDirectory();
    invocation.inputs() = toolEnvironment.inputs(toolContext->workingDirectory());
    invocation.outputs() = outputs;
    invocation.dependencyInfo() = dependencyInfo;
    invocation.logMessage() = logMessage;
    invocation.priority() = toolContext->currentPhaseInvocationPriority();
    toolContext->invocations().push_back(invocation);

    auto variantArchitectureKey = std::make_pair(environment.resolve("variant"), environment.resolve("arch"));
    toolContext->variantArchitectureInvocations()[variantArchitectureKey].push_back(invocation);

    /*
     * Add the auxiliary files.
     */
    toolContext->auxiliaryFiles().insert(toolContext->auxiliaryFiles().end(), auxiliaryFiles.begin(), auxiliaryFiles.end());

    /*
     * Add the Swift module info so the module can be copied.
     */
    auto swiftModuleInfo = Tool::SwiftModuleInfo(
        environment.resolve("arch"),
        moduleName,
        modulePath,
        SwiftDocPath(moduleName, modulePath),
        headerPath,
        pbxsetting::Type::ParseBoolean(environment.resolve("SWIFT_INSTALL_OBJC_HEADER")));
    toolContext->swiftModuleInfo().push_back(swiftModuleInfo);

    /*
     * Record compilation information for linking.
     */
    Tool::CompilationInfo *compilationInfo = &toolContext->compilationInfo();

    /* Default to Clang as a linker. */
    if (compilationInfo->linkerDriver().empty()) {
        compilationInfo->linkerDriver() = "clang";
    }

    // TODO(grp): For multi-arch builds the below flags get added twice.

    /* Add Swift libraries to linker arguments. */
    std::string swiftLibraryPath = SwiftLibraryPath(environment, toolContext->sdk(), toolContext->toolchains());
    if (!swiftLibraryPath.empty()) {
        compilationInfo->linkerArguments().push_back("-L" + swiftLibraryPath);
    } else {
        fprintf(stderr, "warning: unable to find Swift libraries\n");
    }

    /* Add Swift module to the linked result to allow debugging. */
    if (pbxsetting::Type::ParseBoolean(environment.resolve("GCC_GENERATE_DEBUGGING_SYMBOLS"))) {
        compilationInfo->linkerArguments().push_back("-Xlinker");
        compilationInfo->linkerArguments().push_back("-add_ast_path");
        compilationInfo->linkerArguments().push_back("-Xlinker");
        compilationInfo->linkerArguments().push_back(modulePath);
    }
}

std::unique_ptr<Tool::SwiftResolver> Tool::SwiftResolver::
Create(pbxspec::Manager::shared_ptr const &specManager, std::vector<std::string> const &specDomains)
{
    pbxspec::PBX::Compiler::shared_ptr swiftTool = specManager->compiler(Tool::SwiftResolver::ToolIdentifier(), specDomains);
    if (swiftTool == nullptr) {
        fprintf(stderr, "warning: could not find asset catalog compiler\n");
        return nullptr;
    }

    return std::unique_ptr<Tool::SwiftResolver>(new Tool::SwiftResolver(swiftTool));
}

