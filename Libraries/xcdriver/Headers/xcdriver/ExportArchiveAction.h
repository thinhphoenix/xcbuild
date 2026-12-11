/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#ifndef __xcdriver_ExportArchiveAction_h
#define __xcdriver_ExportArchiveAction_h

namespace libutil { class Filesystem; }
namespace process { class Context; }
namespace process { class User; }

namespace xcdriver {

class Options;

class ExportArchiveAction {
private:
    ExportArchiveAction();
    ~ExportArchiveAction();

public:
    static int
    Run(process::User const *user, process::Context const *processContext, libutil::Filesystem *filesystem, Options const &options);
};

}

#endif // !__xcdriver_ExportArchiveAction_h
