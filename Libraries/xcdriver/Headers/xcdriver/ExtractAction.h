/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#ifndef __xcdriver_ExtractAction_h
#define __xcdriver_ExtractAction_h

#include <string>

namespace libutil { class Filesystem; }
namespace process { class Context; class Launcher; class User; }

namespace xcdriver {

class Options;

/*
 * `xcbuild extract ...` runs the SDK extractor (sdk-extract) with the
 * remaining command line arguments, so the SDK and the shim developer dir
 * can be prepared through the same executable: `xcbuild extract <Xcode.xip>
 * --devdir`. sdk-extract is looked up next to the driver, in ../bin, or on
 * PATH (override with XCBUILD_SDK_EXTRACT).
 */
class ExtractAction {
private:
    ExtractAction();

public:
    static int
    Run(process::User const *user, process::Context const *processContext, process::Launcher *processLauncher, libutil::Filesystem *filesystem, Options const &options);
};

}

#endif // !__xcdriver_ExtractAction_h
