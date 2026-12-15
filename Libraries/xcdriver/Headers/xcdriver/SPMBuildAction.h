/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#ifndef __xcdriver_SPMBuildAction_h
#define __xcdriver_SPMBuildAction_h

namespace libutil { class Filesystem; }
namespace process { class Context; }
namespace process { class Launcher; }
namespace process { class User; }

namespace xcdriver {

class Options;

class SPMBuildAction {
private:
    SPMBuildAction();
    ~SPMBuildAction();

public:
    static int
    Run(process::User const *user, process::Context const *processContext, process::Launcher *processLauncher, libutil::Filesystem *filesystem, Options const &options);

    /*
     * Whether the current invocation should be handled as a Swift
     * Package build: no -workspace/-project was given, a Package.swift
     * exists in the working directory, and no .xcodeproj/.xcworkspace
     * sits next to it. (Build scripts such as Expo's
     * build-xcframework.sh invoke `xcodebuild build -scheme <Pkg>`
     * from inside a package directory.)
     */
    static bool
    IsSPMBuild(libutil::Filesystem const *filesystem, Options const &options, process::Context const *processContext);
};

}

#endif // !__xcdriver_SPMBuildAction_h
