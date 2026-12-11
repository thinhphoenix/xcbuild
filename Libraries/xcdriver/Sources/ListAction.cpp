/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <xcdriver/ListAction.h>
#include <xcdriver/Action.h>
#include <xcdriver/Options.h>
#include <libutil/Filesystem.h>
#include <libutil/Strings.h>
#include <process/Context.h>
#include <process/User.h>

using xcdriver::ListAction;
using xcdriver::Options;
using libutil::Filesystem;

namespace {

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

void
PrintJsonStringArray(std::string const &indent, std::string const &key, std::vector<std::string> const &values, bool trailingComma)
{
    printf("%s\"%s\" : [", indent.c_str(), key.c_str());
    if (!values.empty()) {
        printf("\n");
        for (size_t i = 0; i < values.size(); i++) {
            printf("%s  \"%s\"%s\n", indent.c_str(), JsonEscape(values[i]).c_str(), i + 1 < values.size() ? "," : "");
        }
        printf("%s", indent.c_str());
    }
    printf("]%s\n", trailingComma ? "," : "");
}

} // anonymous namespace

ListAction::
ListAction()
{
}

ListAction::
~ListAction()
{
}

int ListAction::
Run(process::User const *user, process::Context const *processContext, Filesystem const *filesystem, Options const &options)
{
    ext::optional<pbxbuild::Build::Environment> buildEnvironment = pbxbuild::Build::Environment::Default(user, processContext, filesystem);
    if (!buildEnvironment) {
        fprintf(stderr, "error: couldn't create build environment\n");
        return -1;
    }

    std::vector<pbxsetting::Level> overrideLevels = Action::CreateOverrideLevels(processContext, filesystem, buildEnvironment->baseEnvironment(), options, processContext->currentDirectory());
    xcexecution::Parameters parameters = Action::CreateParameters(options, overrideLevels);

    ext::optional<pbxbuild::WorkspaceContext> context = parameters.loadWorkspace(filesystem, user->userName(), *buildEnvironment, processContext->currentDirectory());
    if (!context) {
        return -1;
    }

    /* Collect all schemes in the workspace. */
    std::vector<xcscheme::XC::Scheme::shared_ptr> schemes;
    for (xcscheme::SchemeGroup::shared_ptr const &schemeGroup : context->schemeGroups()) {
        schemes.insert(schemes.end(), schemeGroup->schemes().begin(), schemeGroup->schemes().end());
    }

    std::sort(schemes.begin(), schemes.end(), [](xcscheme::XC::Scheme::shared_ptr const &a, xcscheme::XC::Scheme::shared_ptr const &b) -> bool {
        return libutil::strcasecmp(a->name().c_str(), b->name().c_str()) < 0;
    });

    auto I = std::unique(schemes.begin(), schemes.end(), [](xcscheme::XC::Scheme::shared_ptr const &a, xcscheme::XC::Scheme::shared_ptr const &b) -> bool {
        return (a->path() == b->path());
    });
    schemes.resize(std::distance(schemes.begin(), I));

    std::vector<std::string> schemeNames;
    for (auto const &scheme : schemes) {
        schemeNames.push_back(scheme->name());
    }

    if (options.json()) {
        if (context->workspace() != nullptr) {
            xcworkspace::XC::Workspace::shared_ptr const &workspace = context->workspace();
            printf("{\n");
            printf("  \"workspace\" : {\n");
            printf("    \"name\" : \"%s\",\n", JsonEscape(workspace->name()).c_str());
            PrintJsonStringArray("    ", "schemes", schemeNames, false);
            printf("  }\n");
            printf("}\n");
        } else if (context->project() != nullptr) {
            pbxproj::PBX::Project::shared_ptr const &project = context->project();
            std::vector<std::string> targetNames;
            for (auto const &target : project->targets()) {
                targetNames.push_back(target->name());
            }
            std::vector<std::string> configurationNames;
            if (project->buildConfigurationList()) {
                for (auto const &configuration : project->buildConfigurationList()->buildConfigurations()) {
                    configurationNames.push_back(configuration->name());
                }
            }
            printf("{\n");
            printf("  \"project\" : {\n");
            PrintJsonStringArray("    ", "configurations", configurationNames, true);
            printf("    \"name\" : \"%s\",\n", JsonEscape(project->name()).c_str());
            PrintJsonStringArray("    ", "schemes", schemeNames, true);
            PrintJsonStringArray("    ", "targets", targetNames, false);
            printf("  }\n");
            printf("}\n");
        }
        return 0;
    }

    if (context->workspace() != nullptr) {
        xcworkspace::XC::Workspace::shared_ptr const &workspace = context->workspace();

        printf("Information about workspace \"%s\":\n", workspace->name().c_str());

        if (schemes.empty()) {
            printf("\n%4sThis workspace contains no scheme.\n", "");
        } else {
            printf("%4sSchemes:\n", "");
            for (auto const &scheme : schemes) {
                printf("%8s%s\n", "", scheme->name().c_str());
            }
            printf("\n");
        }
    } else if (context->project() != nullptr) {
        pbxproj::PBX::Project::shared_ptr const &project = context->project();

        printf("Information about project \"%s\":\n", project->name().c_str());

        if (!project->targets().empty()) {
            printf("%4sTargets:\n", "");
            for (auto const &target : project->targets()) {
                printf("%8s%s\n", "", target->name().c_str());
            }
        } else {
            printf("%4sThis project contains no targets.\n", "");
        }
        printf("\n");

        if (project->buildConfigurationList()) {
            printf("%4sBuild Configurations:\n", "");
            for (auto const &config : project->buildConfigurationList()->buildConfigurations()) {
                printf("%8s%s\n", "", config->name().c_str());
            }
            printf("\n%4sIf no build configuration is specified and -scheme is not passed then \"%s\" is used.\n", "", project->buildConfigurationList()->defaultConfigurationName().c_str());
        } else {
            printf("%4sThis project contains no build configurations.\n", "");
        }
        printf("\n");

        if (schemes.empty()) {
            printf("\n%4sThis project contains no scheme.\n", "");
        } else {
            printf("%4sSchemes:\n", "");
            for (auto const &scheme : schemes) {
                printf("%8s%s\n", "", scheme->name().c_str());
            }
            printf("\n");
        }
    }

    return 0;
}
