/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <pbxbuild/Phase/HeadersResolver.h>
#include <pbxbuild/Phase/Environment.h>
#include <pbxbuild/Phase/Context.h>
#include <pbxbuild/Phase/File.h>
#include <pbxbuild/Tool/CopyResolver.h>
#include <pbxbuild/Tool/SymlinkResolver.h>
#include <pbxbuild/Tool/AuxiliaryFile.h>
#include <libutil/FSUtil.h>
#include <libutil/Filesystem.h>
#include <pbxsetting/Type.h>

#include <algorithm>

namespace Phase = pbxbuild::Phase;
namespace Tool = pbxbuild::Tool;
using libutil::Filesystem;

Phase::HeadersResolver::
HeadersResolver(pbxproj::PBX::HeadersBuildPhase::shared_ptr const &buildPhase) :
    _buildPhase(buildPhase)
{
}

Phase::HeadersResolver::
~HeadersResolver()
{
}

bool Phase::HeadersResolver::
resolve(Phase::Environment const &phaseEnvironment, Phase::Context *phaseContext)
{
    Target::Environment const &targetEnvironment = phaseEnvironment.targetEnvironment();
    pbxsetting::Environment const &environment = targetEnvironment.environment();

    Tool::CopyResolver const *copyResolver = phaseContext->copyResolver(phaseEnvironment);
    if (copyResolver == nullptr) {
        return false;
    }

    std::string targetBuildDirectory = environment.resolve("TARGET_BUILD_DIR");
    std::string publicOutputDirectory = targetBuildDirectory + "/" + environment.resolve("PUBLIC_HEADERS_FOLDER_PATH");
    std::string privateOutputDirectory = targetBuildDirectory + "/" + environment.resolve("PRIVATE_HEADERS_FOLDER_PATH");

    /*
     * Non-wrapper products that define a module (CocoaPods' library pods,
     * e.g. NitroImage or ExpoModulesCore) put their module map and
     * umbrella header in `$(TARGET_BUILD_DIR)` — CocoaPods' own script
     * phases `ditto` them there. The umbrella header imports the module's
     * headers by bare name, and the importer resolves those relative to
     * the umbrella's directory, so the headers have to sit next to it.
     * Xcode installs a library's headers into the product directory for
     * exactly this reason; the Headers build phase attributes (CocoaPods
     * marks these `Project`, not `Public`) only control the wrapper
     * `Headers/` layout, so copy every header here.
     */
    std::string wrapperExtension = environment.resolve("WRAPPER_EXTENSION");
    bool copiesModuleHeaders =
        pbxsetting::Type::ParseBoolean(environment.resolve("DEFINES_MODULE")) &&
        (wrapperExtension == "a" || wrapperExtension == "dylib" || wrapperExtension == "so");

    std::vector<Tool::Input> files = Phase::File::ResolveBuildFiles(Filesystem::GetDefaultUNSAFE(), phaseEnvironment, environment, _buildPhase->files());

    for (Tool::Input const &file : files) {
        /*
         * Module maps belong in the product's Modules/ directory under
         * the fixed name module.modulemap (where clang looks for the
         * framework module), not among the copied headers.
         */
        if (libutil::FSUtil::GetFileExtension(file.path()) == "modulemap") {
            std::string modulesDirectory = targetBuildDirectory + "/" + environment.resolve("FULL_PRODUCT_NAME") + "/Modules";
            auto moduleMapFile = Tool::AuxiliaryFile::File(modulesDirectory + "/module.modulemap", file.path());
            phaseContext->toolContext().auxiliaryFiles().push_back(moduleMapFile);
            continue;
        }

        std::vector<std::string> const &attributes = file.attributes().value_or(std::vector<std::string>());
        bool isPublic  = std::find(attributes.begin(), attributes.end(), "Public") != attributes.end();
        bool isPrivate = std::find(attributes.begin(), attributes.end(), "Private") != attributes.end();

        if (copiesModuleHeaders) {
            /*
             * Symlink rather than copy: the same headers are also reachable
             * through the public header search path (Pods/Headers/Public/
             * <Pod>), and clang deduplicates symlinked paths to the same
             * file, whereas two physical copies cause "duplicate interface
             * definition" when a module umbrella is built.
             */
            Tool::SymlinkResolver const *symlinkResolver = phaseContext->symlinkResolver(phaseEnvironment);
            if (symlinkResolver != nullptr) {
                std::string const &workingDirectory = phaseContext->toolContext().workingDirectory();
                std::string sourcePath = libutil::FSUtil::ResolveRelativePath(file.path(), workingDirectory);
                std::string symlinkPath = targetBuildDirectory + "/" + libutil::FSUtil::GetBaseName(file.path());
                symlinkResolver->resolve(&phaseContext->toolContext(), workingDirectory, symlinkPath, sourcePath);
            } else {
                copyResolver->resolve(&phaseContext->toolContext(), environment, { file }, targetBuildDirectory, "CpHeader");
            }
            continue;
        }

        std::string const &outputDirectory = (isPublic ? publicOutputDirectory : privateOutputDirectory);

        if (isPublic || isPrivate) {
            copyResolver->resolve(&phaseContext->toolContext(), environment, { file }, outputDirectory, "CpHeader");
        }
    }

    return true;
}
