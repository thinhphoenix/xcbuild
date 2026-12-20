/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#ifndef __pbxbuild_SwiftPackage_Build_h
#define __pbxbuild_SwiftPackage_Build_h

#include <ext/optional>

#include <map>
#include <string>
#include <vector>

namespace libutil { class Filesystem; }
namespace process { class Context; }
namespace process { class User; }

namespace pbxbuild { namespace SwiftPackage {

/*
 * Parameters for building a Swift package product. The driver fills these
 * from its command-line options; a project build fills them from the target
 * environment for the package products a target depends on.
 */
struct BuildParameters {
    /* Directory containing Package.swift. */
    std::string                        packageDirectory;
    std::string                        configuration;
    std::string                        sdk;
    std::string                        arch;
    std::string                        derivedDataPath;
    std::string                        scheme;
    std::vector<std::string>           actions;

    /* Command-line build settings (SYMROOT, OBJROOT, OTHER_LDFLAGS, ...). */
    std::map<std::string, std::string>  settings;

public:
    BuildParameters();
};

/*
 * The artifacts produced for a package product.
 */
struct ProductArtifacts {
    std::string              name;
    std::string              type;
    std::string              frameworkPath;
    std::string              archivePath;
    std::vector<std::string> swiftmodulePaths;
    std::vector<std::string> moduleMapPaths;
    std::vector<std::string> headerSearchPaths;
    std::vector<std::string> linkerFlags;

public:
    ProductArtifacts();
};

/*
 * Builds a Swift package product with the Linux toolchain shims, producing
 * the layout Xcode's SPM build produces.
 */
class Build {
public:
    static ext::optional<ProductArtifacts>
    Run(
        BuildParameters const &parameters,
        process::User const *user,
        process::Context const *processContext,
        libutil::Filesystem *filesystem);
};

} }

#endif // !__pbxbuild_SwiftPackage_Build_h
