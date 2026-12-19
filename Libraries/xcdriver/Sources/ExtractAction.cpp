/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <xcdriver/ExtractAction.h>
#include <xcdriver/Options.h>
#include <ext/optional>
#include <libutil/Filesystem.h>
#include <libutil/FSUtil.h>
#include <process/Context.h>
#include <process/Launcher.h>
#include <process/MemoryContext.h>

#include <vector>

using xcdriver::ExtractAction;
using xcdriver::Options;
using libutil::Filesystem;
using libutil::FSUtil;

static ext::optional<std::string>
FindSDKExtract(process::Context const *processContext, Filesystem *filesystem)
{
    if (ext::optional<std::string> overridePath = processContext->environmentVariable("XCBUILD_SDK_EXTRACT")) {
        return overridePath;
    }

    /*
     * Installed layout puts sdk-extract next to the xcbuild launcher
     * (<prefix>/bin); a source build keeps it under the sdk-extract target.
     */
    std::string executable = FSUtil::ResolveRelativePath(processContext->executablePath(), processContext->currentDirectory());
    std::string directory = FSUtil::GetDirectoryName(executable);
    std::vector<std::string> candidates = {
        directory + "/sdk-extract",
        directory + "/../bin/sdk-extract",
        directory + "/../tools/sdk-extract/target/release/sdk-extract",
    };
    for (std::string const &candidate : candidates) {
        if (filesystem->exists(candidate)) {
            return candidate;
        }
    }

    return filesystem->findExecutable("sdk-extract", processContext->executableSearchPaths());
}

int ExtractAction::
Run(process::User const *user, process::Context const *processContext, process::Launcher *processLauncher, Filesystem *filesystem, Options const &options)
{
    ext::optional<std::string> executable = FindSDKExtract(processContext, filesystem);
    if (!executable) {
        fprintf(stderr, "error: sdk-extract not found (install xcbuild or set XCBUILD_SDK_EXTRACT)\n");
        return 1;
    }

    process::MemoryContext context(
        *executable,
        processContext->currentDirectory(),
        options.extractArguments(),
        processContext->environmentVariables());
    ext::optional<int> exitCode = processLauncher->launch(filesystem, &context);
    if (!exitCode) {
        return 1;
    }
    return *exitCode;
}
