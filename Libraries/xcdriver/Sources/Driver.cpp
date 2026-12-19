/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <xcdriver/Driver.h>
#include <xcdriver/Action.h>
#include <xcdriver/Options.h>
#include <xcdriver/BuildAction.h>
#include <xcdriver/ExportArchiveAction.h>
#include <xcdriver/ExtractAction.h>
#include <xcdriver/FindAction.h>
#include <xcdriver/HelpAction.h>
#include <xcdriver/LicenseAction.h>
#include <xcdriver/ListAction.h>
#include <xcdriver/ShowDestinationsAction.h>
#include <xcdriver/ShowSDKsAction.h>
#include <xcdriver/ShowBuildSettingsAction.h>
#include <xcdriver/UsageAction.h>
#include <xcdriver/VersionAction.h>
#include <libutil/Filesystem.h>
#include <process/Context.h>

#include <string>
#include <vector>

using xcdriver::Driver;
using xcdriver::Action;
using xcdriver::Options;
using libutil::Filesystem;

Driver::
Driver()
{
}

Driver::
~Driver()
{
}

int Driver::
Run(process::User const *user, process::Context const *processContext, process::Launcher *processLauncher, Filesystem *filesystem)
{
    Options options;
    std::pair<bool, std::string> result = libutil::Options::Parse<Options>(&options, processContext->commandLineArguments());
    if (!result.first) {
        fprintf(stderr, "error: %s\n\n", result.second.c_str());
        UsageAction::Run(processContext);
        return 64; // EX_USAGE
    }

    /*
     * Exit-code conventions (matching xcodebuild's sysexits.h usage):
     *   64 usage error, 65 build failure, 66 not found (EX_DATAERR-ish
     *   input missing: project/scheme/archive/plist not found).
     * Actions return 0, -1 (input/environment not found), 1 (failure),
     * or an explicit sysexits-style code (ExportArchiveAction).
     */
    Action::Type action = Action::Determine(options);
    int actionResult = 0;
    switch (action) {
        case Action::Build:
            actionResult = BuildAction::Run(user, processContext, processLauncher, filesystem, options);
            return actionResult == 0 ? 0 : 65;
        case Action::ShowBuildSettings:
            actionResult = ShowBuildSettingsAction::Run(user, processContext, filesystem, options);
            break;
        case Action::List:
            actionResult = ListAction::Run(user, processContext, filesystem, options);
            break;
        case Action::Version:
            actionResult = VersionAction::Run(user, processContext, filesystem, options);
            break;
        case Action::Usage:
            return UsageAction::Run(processContext);
        case Action::Help:
            return HelpAction::Run(processContext);
        case Action::License:
            return LicenseAction::Run();
        case Action::CheckFirstLaunch:
            fprintf(stderr, "warning: check first launch not implemented\n");
            return 0;
        case Action::ShowSDKs:
            actionResult = ShowSDKsAction::Run(user, processContext, filesystem, options);
            break;
        case Action::ShowDestinations:
            actionResult = ShowDestinationsAction::Run(user, processContext, filesystem, options);
            break;
        case Action::Find:
            actionResult = FindAction::Run(user, processContext, filesystem, options);
            break;
        case Action::ExportArchive: {
            int exportResult = ExportArchiveAction::Run(user, processContext, filesystem, options);
            return exportResult < 0 ? 66 : exportResult;
        }
        case Action::Localizations:
            fprintf(stderr, "warning: localizations not implemented\n");
            return 0;
        case Action::Extract:
            return ExtractAction::Run(user, processContext, processLauncher, filesystem, options);
    }

    if (actionResult == 0) {
        return 0;
    }
    if (actionResult >= 64) {
        return actionResult;
    }
    /* Query-action failures are input-not-found (missing project,
     * scheme or SDK) in practice. */
    return 66;
}
