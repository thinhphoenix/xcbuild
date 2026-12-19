/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <pbxbuild/Phase/ModuleMapResolver.h>
#include <pbxbuild/Phase/Environment.h>
#include <pbxbuild/Phase/Context.h>
#include <pbxbuild/Tool/CopyResolver.h>
#include <pbxbuild/Tool/ModuleMapResolver.h>
#include <pbxsetting/Environment.h>
#include <pbxsetting/Type.h>
#include <libutil/FSUtil.h>

namespace Phase = pbxbuild::Phase;
namespace Tool = pbxbuild::Tool;
using libutil::FSUtil;

Phase::ModuleMapResolver::
ModuleMapResolver()
{
}

Phase::ModuleMapResolver::
~ModuleMapResolver()
{
}

static void
ProcessModuleMap(
    Tool::Context *toolContext,
    pbxsetting::Environment const &environment,
    Tool::CopyResolver const *copyResolver,
    Tool::ModuleMapInfo::Entry const &entry,
    std::string const &swiftSection)
{
    /* Define source module map. */
    auto auxiliaryFile = Tool::AuxiliaryFile(entry.intermediatePath(), { entry.contents() });
    toolContext->auxiliaryFiles().push_back(auxiliaryFile);

    /*
     * The installed module map is what consumers import. A framework with
     * Swift code exposes its Swift classes through the generated
     * <Module>-Swift.h, which the module map does not declare; Xcode's
     * module map declares it as a Swift submodule. Keep it out of the
     * intermediate module map: the pod's own Swift compile reads that one
     * before the header is generated, and a missing header fails the module.
     */
    std::string copyPath = entry.intermediatePath();
    if (!swiftSection.empty()) {
        /*
         * CopyResolver names the output after the input, so the consumer map
         * must itself be called module.modulemap - keep it in a subdirectory
         * (created now, the auxiliary write runs before any invocation).
         */
        std::string consumerDirectory = FSUtil::GetDirectoryName(entry.intermediatePath()) + "/ModuleMap";
        libutil::Filesystem::GetDefaultUNSAFE()->createDirectory(consumerDirectory, true);
        copyPath = consumerDirectory + "/module.modulemap";
        toolContext->auxiliaryFiles().push_back(Tool::AuxiliaryFile(copyPath, {
            entry.contents(),
            Tool::AuxiliaryFile::Chunk::Data(std::vector<uint8_t>(swiftSection.begin(), swiftSection.end())),
        }));
    }

    /* Copy in the module map as part of the build. */
    Tool::Input input = Tool::Input(copyPath, nullptr);
    copyResolver->resolve(toolContext, environment, { input }, FSUtil::GetDirectoryName(entry.finalPath()), "Ditto");
}

bool Phase::ModuleMapResolver::
resolve(Phase::Environment const &phaseEnvironment, Phase::Context *phaseContext) const
{
    pbxsetting::Environment const &environment = phaseEnvironment.targetEnvironment().environment();

    std::unique_ptr<Tool::ModuleMapResolver> moduleMapResolver = Tool::ModuleMapResolver::Create();
    if (moduleMapResolver == nullptr) {
        return false;
    }

    Tool::CopyResolver const *copyResolver = phaseContext->copyResolver(phaseEnvironment);
    if (copyResolver == nullptr) {
        fprintf(stderr, "warning: failed to get copy tool for module map\n");
        return false;
    }

    /*
     * Create the module map info. Note this is required even if a module is not defined, in order to
     * have the module map info populated for other consumers of it.
     */
    moduleMapResolver->resolve(&phaseContext->toolContext(), environment, phaseEnvironment.target());

    /*
     * Check if creating module maps is even requested.
     */
    if (pbxsetting::Type::ParseBoolean(environment.resolve("DEFINES_MODULE"))) {
        /*
         * Write the module maps as auxiliary temporary files, then copy them to the product..
         */
        Tool::ModuleMapInfo const &moduleMapInfo = phaseContext->toolContext().moduleMapInfo();

        if (ext::optional<Tool::ModuleMapInfo::Entry> const &entry = moduleMapInfo.moduleMap()) {
            /*
             * A framework with Swift code exposes its Swift classes through
             * the generated <Module>-Swift.h. Xcode's module map declares it
             * as a Swift submodule, otherwise `@import <Module>` cannot see
             * the Swift classes.
             */
            std::string swiftSection;
            std::string moduleName = environment.resolve("PRODUCT_MODULE_NAME");
            std::string swiftHeaderName = environment.resolve("SWIFT_OBJC_INTERFACE_HEADER_NAME");
            if (swiftHeaderName.empty() && !moduleName.empty() && !environment.resolve("SWIFT_VERSION").empty()) {
                swiftHeaderName = moduleName + "-Swift.h";
            }
            if (!swiftHeaderName.empty() && !moduleName.empty()) {
                std::string modulesDirectory = FSUtil::GetDirectoryName(entry->finalPath());
                std::string swiftHeaderPath = environment.resolve("TARGET_BUILD_DIR") + "/" + environment.resolve("PUBLIC_HEADERS_FOLDER_PATH") + "/" + swiftHeaderName;
                std::string relativeHeader = FSUtil::GetRelativePath(swiftHeaderPath, modulesDirectory);
                swiftSection = "\n\nmodule " + moduleName + ".Swift {\n  header \"" + relativeHeader + "\"\n  requires objc\n}\n";
            }

            ProcessModuleMap(&phaseContext->toolContext(), environment, copyResolver, *entry, swiftSection);
        } else {
            fprintf(stderr, "warning: target defines module, but has no umbrella header\n");
        }

        if (ext::optional<Tool::ModuleMapInfo::Entry> const &entry = moduleMapInfo.privateModuleMap()) {
            ProcessModuleMap(&phaseContext->toolContext(), environment, copyResolver, *entry, std::string());
        }
    }

    return true;
}

