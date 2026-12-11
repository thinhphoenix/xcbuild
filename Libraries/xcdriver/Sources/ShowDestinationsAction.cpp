/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <xcdriver/ShowDestinationsAction.h>
#include <xcdriver/Options.h>
#include <xcsdk/Configuration.h>
#include <xcsdk/Environment.h>
#include <xcsdk/SDK/Manager.h>
#include <xcsdk/SDK/Platform.h>
#include <xcsdk/SDK/Target.h>
#include <libutil/Filesystem.h>
#include <process/Context.h>

#include <string>
#include <vector>

using xcdriver::ShowDestinationsAction;
using xcdriver::Options;
using libutil::Filesystem;

ShowDestinationsAction::
ShowDestinationsAction()
{
}

ShowDestinationsAction::
~ShowDestinationsAction()
{
}

namespace {

struct Destination {
    std::string platform;
    std::string name;
    std::string os;
    std::string arch;
};

/*
 * Linux has no attached devices or simulators (the iOS Simulator
 * requires macOS), so destinations here are the generic per-SDK
 * destinations real xcodebuild lists alongside physical devices:
 * "Any iOS Device", "Any iOS Simulator Device", and so on.
 */
std::vector<Destination>
DestinationsForManager(std::shared_ptr<xcsdk::SDK::Manager> const &manager)
{
    std::vector<Destination> destinations;
    for (auto const &platform : manager->platforms()) {
        for (auto const &target : platform->targets()) {
            std::string canonical = target->canonicalName().value_or(target->bundleName());
            Destination destination;
            destination.os = target->version().value_or("");
            destination.arch = "arm64";
            struct Mapping {
                std::string prefix;
                std::string platform;
                std::string name;
            };
            static std::vector<Mapping> mappings = {
                { "iphoneos", "iOS", "Any iOS Device" },
                { "iphonesimulator", "iOS Simulator", "Any iOS Simulator Device" },
                { "appletvos", "tvOS", "Any tvOS Device" },
                { "appletvsimulator", "tvOS Simulator", "Any tvOS Simulator Device" },
                { "watchos", "watchOS", "Any watchOS Device" },
                { "watchsimulator", "watchOS Simulator", "Any watchOS Simulator Device" },
                { "xros", "visionOS", "Any visionOS Device" },
                { "xrsimulator", "visionOS Simulator", "Any visionOS Simulator Device" },
                { "macosx", "macOS", "Any Mac" },
            };
            for (auto const &mapping : mappings) {
                if (canonical.compare(0, mapping.prefix.size(), mapping.prefix) == 0) {
                    destination.platform = mapping.platform;
                    destination.name = mapping.name;
                    break;
                }
            }
            if (destination.platform.empty()) {
                destination.platform = platform->name();
                destination.name = "Any " + destination.platform + " Device";
            }
            bool duplicate = false;
            for (auto const &existing : destinations) {
                if (existing.platform == destination.platform && existing.name == destination.name && existing.os == destination.os) {
                    duplicate = true;
                    break;
                }
            }
            if (!duplicate) {
                destinations.push_back(destination);
            }
        }
    }
    return destinations;
}

std::string
JsonEscape(std::string const &value)
{
    std::string out;
    for (char c : value) {
        switch (c) {
            case '"': out += "\\\""; break;
            case '\\': out += "\\\\"; break;
            case '\n': out += "\\n"; break;
            case '\r': out += "\\r"; break;
            case '\t': out += "\\t"; break;
            default:
                if (static_cast<unsigned char>(c) < 0x20) {
                    char buffer[8];
                    snprintf(buffer, sizeof(buffer), "\\u%04x", c);
                    out += buffer;
                } else {
                    out += c;
                }
                break;
        }
    }
    return out;
}

} // anonymous namespace

int ShowDestinationsAction::
Run(process::User const *user, process::Context const *processContext, Filesystem const *filesystem, Options const &options)
{
    ext::optional<std::string> developerRoot = xcsdk::Environment::DeveloperRoot(user, processContext, filesystem);
    if (!developerRoot) {
        fprintf(stderr, "error: unable to find developer dir\n");
        return -1;
    }

    auto configuration = xcsdk::Configuration::Load(filesystem, xcsdk::Configuration::DefaultPaths(user, processContext));
    auto manager = xcsdk::SDK::Manager::Open(filesystem, *developerRoot, configuration);
    if (manager == nullptr) {
        fprintf(stderr, "error: unable to open developer directory\n");
        return -1;
    }

    std::vector<Destination> destinations = DestinationsForManager(manager);

    if (options.json()) {
        printf("[\n");
        printf("  {\n");
        printf("    \"destinations\" : [\n");
        for (size_t i = 0; i < destinations.size(); i++) {
            Destination const &d = destinations[i];
            printf("      {\n");
            printf("        \"destination\" : {\n");
            printf("          \"arch\" : \"%s\",\n", JsonEscape(d.arch).c_str());
            printf("          \"id\" : \"00000000-0000-0000-0000-000000000000\",\n");
            printf("          \"name\" : \"%s\",\n", JsonEscape(d.name).c_str());
            if (!d.os.empty()) {
                printf("          \"os\" : \"%s\",\n", JsonEscape(d.os).c_str());
            }
            printf("          \"platform\" : \"%s\"\n", JsonEscape(d.platform).c_str());
            printf("        }\n");
            printf("      }%s\n", i + 1 < destinations.size() ? "," : "");
        }
        printf("    ]\n");
        printf("  }\n");
        printf("]\n");
        return 0;
    }

    std::string schemeName = options.scheme().value_or("");
    if (!schemeName.empty()) {
        printf("Available destinations for the \"%s\" scheme:\n", schemeName.c_str());
    } else {
        printf("Available destinations:\n");
    }
    for (auto const &destination : destinations) {
        printf("    { platform:%s, id:00000000-0000-0000-0000-000000000000, name:%s }\n",
            destination.platform.c_str(), destination.name.c_str());
    }
    return 0;
}
