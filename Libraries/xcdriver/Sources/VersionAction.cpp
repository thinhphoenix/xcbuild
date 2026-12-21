/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <xcdriver/VersionAction.h>
#include <xcdriver/Options.h>
#include <xcsdk/Configuration.h>
#include <xcsdk/Environment.h>
#include <xcsdk/SDK/Manager.h>
#include <xcsdk/SDK/Platform.h>
#include <xcsdk/SDK/PlatformVersion.h>
#include <xcsdk/SDK/Product.h>
#include <xcsdk/SDK/Target.h>
#include <plist/Dictionary.h>
#include <plist/String.h>
#include <plist/Format/Any.h>
#include <libutil/FSUtil.h>
#include <libutil/Filesystem.h>
#include <process/Context.h>

using xcdriver::VersionAction;
using xcdriver::Options;
using libutil::Filesystem;

/*
 * xcbuild's own release version, printed after the Xcode-compatible lines.
 * Keep in sync with the git tag and the Scoop manifest when cutting a release.
 */
static char const kXCBuildVersion[] = "0.5.2";

VersionAction::
VersionAction()
{
}

VersionAction::
~VersionAction()
{
}

int VersionAction::
Run(process::User const *user, process::Context const *processContext, Filesystem const *filesystem, Options const &options)
{
    if (!options.sdk()) {
        /*
         * Report the Xcode version from version.plist next to (or inside)
         * the developer directory, in the exact format real xcodebuild
         * uses ("Xcode <version>\nBuild version <build>") — build scripts
         * (React Native, Flutter, CocoaPods checks) parse these lines.
         * Fall back to xcbuild's own version when unavailable.
         */
        std::string xcodeVersion;
        std::string buildVersion;
        if (auto developerRoot = xcsdk::Environment::DeveloperRoot(user, processContext, filesystem)) {
            std::vector<std::string> candidates = {
                *developerRoot + "/version.plist",
                libutil::FSUtil::GetDirectoryName(*developerRoot) + "/version.plist",
            };
            for (std::string const &candidate : candidates) {
                std::vector<uint8_t> contents;
                if (!filesystem->read(&contents, candidate)) {
                    continue;
                }
                auto parsed = plist::Format::Any::Deserialize(contents);
                plist::Dictionary *dict = plist::CastTo<plist::Dictionary>(parsed.first.get());
                if (dict == nullptr) {
                    continue;
                }
                if (auto v = dict->value<plist::String>("CFBundleShortVersionString")) {
                    xcodeVersion = v->value();
                }
                if (auto v = dict->value<plist::String>("ProductBuildVersion")) {
                    buildVersion = v->value();
                }
                if (!xcodeVersion.empty()) {
                    break;
                }
            }
        }
        if (!xcodeVersion.empty()) {
            printf("Xcode %s\n", xcodeVersion.c_str());
            printf("Build version %s\n", buildVersion.empty() ? "1" : buildVersion.c_str());
            printf("xcbuild %s\n", kXCBuildVersion);
        } else {
            printf("xcbuild %s\n", kXCBuildVersion);
            printf("Build version 1\n");
        }
    } else {
        ext::optional<std::string> developerRoot = xcsdk::Environment::DeveloperRoot(user, processContext, filesystem);
        if (!developerRoot) {
            fprintf(stderr, "error: unable to find developer dir\n");
            return 1;
        }

        auto configuration = xcsdk::Configuration::Load(filesystem, xcsdk::Configuration::DefaultPaths(user, processContext));
        auto manager = xcsdk::SDK::Manager::Open(filesystem, *developerRoot, configuration);
        if (manager == nullptr) {
            fprintf(stderr, "error: unable to open developer directory\n");
            return 1;
        }

        xcsdk::SDK::Target::shared_ptr target = manager->findTarget(filesystem, *options.sdk());
        if (target == nullptr) {
            fprintf(stderr, "error: cannot find sdk '%s'\n", options.sdk()->c_str());
            return 1;
        }

        /* Use over a standard map to preserve key order. */
        auto values = plist::Dictionary::New();

        if (target->version()) {
            values->set("SDKVersion", plist::String::New(*target->version()));
        }
        values->set("Path", plist::String::New(target->path()));
        if (target->platform()->version()) {
            values->set("PlatformVersion", plist::String::New(*target->platform()->version()));
        }
        values->set("PlatformPath", plist::String::New(target->platform()->path()));
        if (auto product = target->product()) {
            if (product->buildVersion()) {
                values->set("ProductBuildVersion", plist::String::New(*product->buildVersion()));
            }
            if (product->copyright()) {
                values->set("ProductCopyright", plist::String::New(*product->copyright()));
            }
            if (product->name()) {
                values->set("ProductName", plist::String::New(*product->name()));
            }
            if (product->userVisibleVersion()) {
                values->set("ProductUserVisibleVersion", plist::String::New(*product->userVisibleVersion()));
            }
            if (product->version()) {
                values->set("ProductVersion", plist::String::New(*product->version()));
            }
        }

        if (options.actions().empty()) {
            fprintf(stdout,
                "%s - %s (%s)\n",
                target->bundleName().c_str(),
                target->displayName().value_or(target->bundleName()).c_str(),
                target->canonicalName().value_or(target->bundleName()).c_str());

            for (size_t n = 0; n < values->count(); n++) {
                if (plist::String const *value = values->value<plist::String>(n)) {
                    fprintf(stdout, "%s: %s\n", values->key(n).c_str(), value->value().c_str());
                }
            }

            fprintf(stdout, "\n");
        } else {
            for (std::string const &action : options.actions()) {
                if (plist::String const *value = values->value<plist::String>(action)) {
                    fprintf(stdout, "%s\n", value->value().c_str());
                }
            }
        }
    }

    return 0;
}
