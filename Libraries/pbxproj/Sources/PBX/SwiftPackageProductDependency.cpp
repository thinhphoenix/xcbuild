/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <pbxproj/PBX/SwiftPackageProductDependency.h>
#include <pbxproj/Context.h>
#include <plist/Boolean.h>
#include <plist/Dictionary.h>
#include <plist/String.h>
#include <plist/Keys/Unpack.h>

using pbxproj::PBX::SwiftPackageProductDependency;
using pbxproj::Context;

SwiftPackageProductDependency::
SwiftPackageProductDependency() :
    Object (Isa()),
    _isPlugin(false)
{
}

bool SwiftPackageProductDependency::
parse(Context &context, plist::Dictionary const *dict, std::unordered_set<std::string> *seen, bool check)
{
    if (!Object::parse(context, dict, seen, false)) {
        return false;
    }

    auto unpack = plist::Keys::Unpack("SwiftPackageProductDependency", dict, seen);

    auto PN = unpack.cast <plist::String> ("productName");
    auto P  = unpack.cast <plist::String> ("package");
    auto IP = unpack.coerce <plist::Boolean> ("isPlugin");

    if (!unpack.complete(check)) {
        fprintf(stderr, "%s", unpack.errorText().c_str());
    }

    if (PN != nullptr) {
        _productName = PN->value();
    }

    if (P != nullptr) {
        _packageReference = P->value();
    }

    if (IP != nullptr) {
        _isPlugin = IP->value();
    }

    return true;
}
