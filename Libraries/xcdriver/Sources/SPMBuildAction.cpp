/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

/*
 * SwiftPM invocations: when xcodebuild runs inside a package directory (no
 * project or workspace), synthesize the scheme from the manifest and build
 * the package product. The build itself lives in pbxbuild's
 * SwiftPackage engine, which project builds share.
 */

#include <xcdriver/SPMBuildAction.h>
#include <xcdriver/Options.h>
#include <pbxbuild/SwiftPackage/Build.h>
#include <libutil/Filesystem.h>
#include <libutil/FSUtil.h>
#include <process/Context.h>
#include <process/User.h>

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

bool SPMBuildAction::
IsSPMBuild(Filesystem const *filesystem, Options const &options, process::Context const *processContext)
{
    if (options.workspace() || options.project()) {
        return false;
    }
    std::string const &cwd = processContext->currentDirectory();
    if (!filesystem->exists(cwd + "/Package.swift")) {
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

    pbxbuild::SwiftPackage::BuildParameters parameters;
    parameters.packageDirectory = processContext->currentDirectory();
    if (options.configuration()) {
        parameters.configuration = *options.configuration();
    }
    if (options.sdk()) {
        parameters.sdk = *options.sdk();
    }
    if (options.arch()) {
        parameters.arch = *options.arch();
    }
    if (options.derivedDataPath()) {
        parameters.derivedDataPath = *options.derivedDataPath();
    }
    if (options.scheme()) {
        parameters.scheme = *options.scheme();
    }
    parameters.actions = options.actions();
    for (pbxsetting::Setting const &setting : options.settings()) {
        parameters.settings[setting.name()] = setting.value().raw();
    }

    bool wantsBuild = false;
    for (std::string const &action : options.actions()) {
        if (action != "clean") {
            wantsBuild = true;
        }
    }

    ext::optional<pbxbuild::SwiftPackage::ProductArtifacts> artifacts =
        pbxbuild::SwiftPackage::Build::Run(parameters, user, processContext, filesystem);
    if (!artifacts) {
        return 1;
    }

    if (wantsBuild) {
        printf("** BUILD SUCCEEDED **\n");
    }
    return 0;
}
