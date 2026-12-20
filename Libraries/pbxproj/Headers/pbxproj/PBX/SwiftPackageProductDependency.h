/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#ifndef __pbxproj_PBX_SwiftPackageProductDependency_h
#define __pbxproj_PBX_SwiftPackageProductDependency_h

#include <pbxproj/PBX/Object.h>

namespace pbxproj { namespace PBX {

/*
 * A reference to a product from a Swift package, as listed in a target's
 * `packageProductDependencies` or a build file's `productRef`. The package
 * itself is referenced by blueprint identifier, since package references are
 * parsed by the project that owns them.
 */
class SwiftPackageProductDependency : public Object {
public:
    typedef std::shared_ptr <SwiftPackageProductDependency> shared_ptr;
    typedef std::vector <shared_ptr> vector;

private:
    std::string _productName;
    std::string _packageReference;
    bool        _isPlugin;

public:
    SwiftPackageProductDependency();

public:
    inline std::string const &productName() const
    { return _productName; }

    /* Blueprint identifier of the package reference for this product. */
    inline std::string const &packageReference() const
    { return _packageReference; }

    inline bool isPlugin() const
    { return _isPlugin; }

protected:
    bool parse(Context &context, plist::Dictionary const *dict, std::unordered_set<std::string> *seen, bool check) override;

public:
    static inline char const *Isa()
    { return ISA::XCSwiftPackageProductDependency; }
};

} }

#endif  // !__pbxproj_PBX_SwiftPackageProductDependency_h
