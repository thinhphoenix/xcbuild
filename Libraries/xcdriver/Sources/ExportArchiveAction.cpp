/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <xcdriver/ExportArchiveAction.h>
#include <xcdriver/Options.h>
#include <libutil/Filesystem.h>
#include <libutil/FSUtil.h>
#include <plist/Dictionary.h>
#include <plist/String.h>
#include <plist/Format/Any.h>
#include <plist/Format/XML.h>
#include <process/Context.h>
#include <process/User.h>

#include <cstdlib>
#include <cstdio>
#include <string>
#include <vector>

#if !_WIN32
#include <sys/wait.h>
#endif

using xcdriver::ExportArchiveAction;
using xcdriver::Options;
using libutil::Filesystem;
using libutil::FSUtil;

ExportArchiveAction::
ExportArchiveAction()
{
}

ExportArchiveAction::
~ExportArchiveAction()
{
}

static std::string
ShellQuote(std::string const &value)
{
    std::string out = "'";
    for (char c : value) {
        if (c == '\'') {
            out += "'\\''";
        } else {
            out += c;
        }
    }
    out += "'";
    return out;
}

static int
RunShell(std::string const &command)
{
    int rc = std::system(command.c_str());
    if (rc == -1) {
        return 1;
    }
#if defined(WEXITSTATUS)
    return WEXITSTATUS(rc);
#else
    return rc;
#endif
}

static std::string
ToolchainTool(process::Context const *processContext, std::string const &name)
{
    if (auto developerDir = processContext->environmentVariable("DEVELOPER_DIR")) {
        return *developerDir + "/Toolchains/XcodeDefault.xctoolchain/usr/bin/" + name;
    }
    return name;
}

static std::unique_ptr<plist::Object>
ReadPlist(Filesystem *filesystem, std::string const &path)
{
    std::vector<uint8_t> contents;
    if (!filesystem->read(&contents, path)) {
        return nullptr;
    }
    auto parsed = plist::Format::Any::Deserialize(contents);
    return std::move(parsed.first);
}

static std::string
PlistString(plist::Object *root, std::string const &key)
{
    plist::Dictionary *dict = plist::CastTo<plist::Dictionary>(root);
    if (dict == nullptr) {
        return "";
    }
    if (auto *value = dict->value<plist::String>(key)) {
        return value->value();
    }
    return "";
}

static bool
WritePlistObject(Filesystem *filesystem, plist::Object *object, std::string const &path)
{
    auto serialize = plist::Format::Any::Serialize(object, plist::Format::Any::Create(plist::Format::XML::Create(plist::Format::Encoding::UTF8)));
    if (serialize.first == nullptr) {
        fprintf(stderr, "error: failed to serialize %s: %s\n", path.c_str(), serialize.second.c_str());
        return false;
    }
    return filesystem->write(*serialize.first, path);
}

int ExportArchiveAction::
Run(process::User const *user, process::Context const *processContext, Filesystem *filesystem, Options const &options)
{
    (void)user;
    std::string const &workingDirectory = processContext->currentDirectory();

    if (!options.archivePath() || !options.exportPath() || !options.exportOptionsPlist()) {
        fprintf(stderr, "error: -exportArchive requires -archivePath, -exportPath and -exportOptionsPlist\n");
        return 64;
    }

    std::string archivePath = FSUtil::ResolveRelativePath(*options.archivePath(), workingDirectory);
    std::string exportPath = FSUtil::ResolveRelativePath(*options.exportPath(), workingDirectory);
    std::string exportOptionsPath = FSUtil::ResolveRelativePath(*options.exportOptionsPlist(), workingDirectory);

    std::unique_ptr<plist::Object> exportOptions = ReadPlist(filesystem, exportOptionsPath);
    if (!exportOptions) {
        fprintf(stderr, "error: unable to read export options plist '%s'\n", exportOptionsPath.c_str());
        return 66;
    }
    std::string method = PlistString(exportOptions.get(), "method");
    if (method.empty()) {
        fprintf(stderr, "error: export options plist '%s' has no 'method'\n", exportOptionsPath.c_str());
        return 64;
    }
    std::string signingCertificate = PlistString(exportOptions.get(), "signingCertificate");
    std::string signingStyle = PlistString(exportOptions.get(), "signingStyle");

    /* Locate the built application inside the archive. -archivePath
     * may be given with or without the .xcarchive extension. */
    std::string archiveRoot = archivePath;
    if (FSUtil::GetFileExtension(archivePath) != "xcarchive") {
        archiveRoot += ".xcarchive";
    }
    std::string applicationsDir = archiveRoot + "/Products/Applications";
    std::vector<std::string> apps;
    filesystem->readDirectory(applicationsDir, false, [&](std::string const &filename) -> bool {
        if (FSUtil::GetFileExtension(filename) == "app") {
            apps.push_back(filename);
        }
        return true;
    });
    if (apps.size() != 1) {
        fprintf(stderr, "error: expected exactly one .app in '%s', found %lu\n", applicationsDir.c_str(), (unsigned long)apps.size());
        return 66;
    }
    std::string appName = apps.front();
    std::string appPath = applicationsDir + "/" + appName;

    std::unique_ptr<plist::Object> appInfo = ReadPlist(filesystem, appPath + "/Info.plist");
    std::string bundleId = PlistString(appInfo.get(), "CFBundleIdentifier");
    std::string bundleName = PlistString(appInfo.get(), "CFBundleName");
    if (bundleName.empty()) {
        bundleName = FSUtil::GetBaseName(apps.front());
    }

    /* Stage Payload/<App>.app under the export path. */
    if (!filesystem->createDirectory(exportPath, true)) {
        fprintf(stderr, "error: unable to create export path '%s'\n", exportPath.c_str());
        return 65;
    }
    std::string stagingDir = exportPath + "/.export-staging";
    if (filesystem->type(stagingDir) && *filesystem->type(stagingDir) == Filesystem::Type::Directory) {
        filesystem->removeDirectory(stagingDir, true);
    }
    std::string payloadDir = stagingDir + "/Payload";
    std::string stagedApp = payloadDir + "/" + appName;
    if (!filesystem->createDirectory(payloadDir, true) || !filesystem->copyDirectory(appPath, stagedApp, true)) {
        fprintf(stderr, "error: unable to stage application for export\n");
        return 65;
    }

    /* Provisioning profile: ExportOptions mapping, else environment. */
    std::string profilePath;
    if (auto *dict = plist::CastTo<plist::Dictionary>(exportOptions.get())) {
        if (auto *profiles = dict->value<plist::Dictionary>("provisioningProfiles")) {
            if (auto *profile = profiles->value<plist::String>(bundleId)) {
                profilePath = profile->value();
            }
        }
    }
    if (profilePath.empty()) {
        if (auto envProfile = processContext->environmentVariable("XCBUILD_PROVISIONING_PROFILE")) {
            profilePath = *envProfile;
        }
    }
    if (!profilePath.empty() && (*profilePath.begin() != '/')) {
        profilePath = FSUtil::ResolveRelativePath(profilePath, workingDirectory);
    }
    std::string entitlementsPath;
    if (!profilePath.empty()) {
        if (!filesystem->type(profilePath)) {
            fprintf(stderr, "error: provisioning profile '%s' not found\n", profilePath.c_str());
            return 66;
        }
        if (!filesystem->copyFile(profilePath, stagedApp + "/embedded.mobileprovision")) {
            fprintf(stderr, "error: unable to copy provisioning profile into application\n");
            return 65;
        }
        /* Extract the Entitlements dictionary from the CMS-signed
         * profile with openssl (present on the build host). */
        std::string extractedPath = stagingDir + "/profile.plist";
        std::string extractCmd = "openssl cms -verify -binary -inform DER -in " + ShellQuote(profilePath) +
            " -noverify -out " + ShellQuote(extractedPath) + " 2>/dev/null";
        if (RunShell(extractCmd) == 0) {
            if (auto profileRoot = ReadPlist(filesystem, extractedPath)) {
                if (auto *profileDict = plist::CastTo<plist::Dictionary>(profileRoot.get())) {
                    if (auto *entitlements = profileDict->value("Entitlements")) {
                        entitlementsPath = stagingDir + "/entitlements.plist";
                        if (!WritePlistObject(filesystem, entitlements, entitlementsPath)) {
                            entitlementsPath.clear();
                        }
                    }
                }
            }
        } else {
            fprintf(stderr, "warning: unable to extract entitlements from provisioning profile (openssl cms failed); signing without entitlements\n");
        }
    } else if (signingStyle == "manual") {
        fprintf(stderr, "error: manual signing requires a provisioning profile (provisioningProfiles entry or XCBUILD_PROVISIONING_PROFILE)\n");
        return 65;
    }

    /* Resolve the signing identity. */
    std::string identity = signingCertificate;
    if (identity.empty()) {
        if (auto envIdentity = processContext->environmentVariable("XCBUILD_CODESIGN_IDENTITY")) {
            identity = *envIdentity;
        }
    }
    if (identity.empty()) {
        if (auto p12 = processContext->environmentVariable("XCBUILD_CODESIGN_P12")) {
            (void)p12;
            identity = "*"; // shim: accept the sole certificate in the .p12
        } else {
            identity = "-";
            fprintf(stderr, "warning: no signing identity configured; exporting with ad-hoc signing (method '%s' will not be installable as a distribution build)\n", method.c_str());
        }
    }

    std::string codesign = ToolchainTool(processContext, "codesign");
    std::string signCmd;
    if (!profilePath.empty()) {
        /* The shim picks the team up from the profile via the environment. */
        signCmd += "XCBUILD_PROVISIONING_PROFILE=" + ShellQuote(profilePath) + " ";
    }
    signCmd += ShellQuote(codesign) + " -s " + ShellQuote(identity) + " -f";
    if (!entitlementsPath.empty()) {
        signCmd += " --entitlements " + ShellQuote(entitlementsPath);
    }
    signCmd += " " + ShellQuote(stagedApp);
    if (RunShell(signCmd) != 0) {
        fprintf(stderr, "error: codesign failed for '%s'\n", stagedApp.c_str());
        return 65;
    }

    std::string verifyCmd = ShellQuote(codesign) + " --verify --deep -v " + ShellQuote(stagedApp);
    if (RunShell(verifyCmd) != 0) {
        fprintf(stderr, "error: codesign verification failed for exported application\n");
        return 65;
    }

    std::string ditto = ToolchainTool(processContext, "ditto");
    std::string ipaPath = exportPath + "/" + bundleName + ".ipa";
    std::string zipCmd = ShellQuote(ditto) + " -c -k --sequesterRsrc --keepParent " + ShellQuote(payloadDir) + " " + ShellQuote(ipaPath);
    if (RunShell(zipCmd) != 0) {
        fprintf(stderr, "error: failed to package '%s'\n", ipaPath.c_str());
        return 65;
    }

    filesystem->removeDirectory(stagingDir, true);
    printf("Exported %s to %s\n", appName.c_str(), ipaPath.c_str());
    return 0;
}
