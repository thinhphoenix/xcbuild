/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <gtest/gtest.h>
#include <pbxproj/PBX/Project.h>
#include <pbxproj/PBX/NativeTarget.h>
#include <pbxproj/PBX/BuildPhases.h>
#include <libutil/MemoryFilesystem.h>

using libutil::MemoryFilesystem;
using pbxproj::PBX::BuildFile;
using pbxproj::PBX::FrameworksBuildPhase;
using pbxproj::PBX::NativeTarget;
using pbxproj::PBX::Project;

static std::vector<uint8_t>
Contents(std::string const &string)
{
    return std::vector<uint8_t>(string.begin(), string.end());
}

/*
 * A minimal project with a local and a remote Swift package reference, a
 * target that depends on a package product, and a frameworks build file
 * that links it through `productRef` (the shape Xcode writes for SPM).
 */
static std::string const ProjectContents = R"PBXPROJ(// !$*UTF8*$!
{
        archiveVersion = 1;
        classes = {
        };
        objectVersion = 54;
        objects = {

/* Begin PBXBuildFile section */
                B1 = {isa = PBXBuildFile; productRef = PD1; };
/* End PBXBuildFile section */

/* Begin PBXFrameworksBuildPhase section */
                F1 = {
                        isa = PBXFrameworksBuildPhase;
                        buildActionMask = 2147483647;
                        files = (
                                B1,
                        );
                        runOnlyForDeploymentPostprocessing = 0;
                };
/* End PBXFrameworksBuildPhase section */

/* Begin PBXNativeTarget section */
                T1 = {
                        isa = PBXNativeTarget;
                        buildPhases = (
                                F1,
                        );
                        buildRules = (
                        );
                        dependencies = (
                        );
                        name = App;
                        packageProductDependencies = (
                                PD1,
                        );
                        productName = App;
                        productType = "com.apple.product-type.application";
                };
/* End PBXNativeTarget section */

/* Begin PBXProject section */
                P1 = {
                        isa = PBXProject;
                        packageReferences = (
                                R1,
                                R2,
                        );
                        targets = (
                                T1,
                        );
                };
/* End PBXProject section */

/* Begin XCLocalSwiftPackageReference section */
                R1 = {
                        isa = XCLocalSwiftPackageReference;
                        relativePath = CapApp-SPM;
                };
/* End XCLocalSwiftPackageReference section */

/* Begin XCRemoteSwiftPackageReference section */
                R2 = {
                        isa = XCRemoteSwiftPackageReference;
                        repositoryURL = "https://github.com/ionic-team/capacitor-swift-pm.git";
                        requirement = {
                                kind = upToNextMajorVersion;
                                minimumVersion = 8.0.0;
                        };
                };
/* End XCRemoteSwiftPackageReference section */

/* Begin XCSwiftPackageProductDependency section */
                PD1 = {
                        isa = XCSwiftPackageProductDependency;
                        package = R1;
                        productName = "CapApp-SPM";
                };
/* End XCSwiftPackageProductDependency section */
        };
        rootObject = P1;
}
)PBXPROJ";

TEST(Project, SwiftPackageObjects)
{
    MemoryFilesystem filesystem({
        MemoryFilesystem::Entry::Directory("App.xcodeproj", {
            MemoryFilesystem::Entry::File("project.pbxproj", Contents(ProjectContents)),
        }),
    });

    testing::internal::CaptureStderr();
    Project::shared_ptr project = Project::Open(&filesystem, filesystem.path("App.xcodeproj"));
    std::string messages = testing::internal::GetCapturedStderr();
    ASSERT_NE(project, nullptr);
    EXPECT_EQ(messages.find("unhandled"), std::string::npos) << messages;

    ASSERT_EQ(project->packageReferences().size(), 2);
    Project::PackageReference const &local = project->packageReferences()[0];
    EXPECT_EQ(local.blueprintIdentifier(), "R1");
    EXPECT_EQ(local.kind(), Project::PackageReference::Kind::Local);
    EXPECT_EQ(local.relativePath(), "CapApp-SPM");

    Project::PackageReference const &remote = project->packageReferences()[1];
    EXPECT_EQ(remote.blueprintIdentifier(), "R2");
    EXPECT_EQ(remote.kind(), Project::PackageReference::Kind::Remote);
    EXPECT_EQ(remote.repositoryURL(), "https://github.com/ionic-team/capacitor-swift-pm.git");
    EXPECT_EQ(remote.requirementKind(), "upToNextMajorVersion");
    EXPECT_EQ(remote.minimumVersion(), "8.0.0");

    ASSERT_EQ(project->targets().size(), 1);
    NativeTarget::shared_ptr target = std::static_pointer_cast<NativeTarget>(project->targets()[0]);
    ASSERT_EQ(target->packageProductDependencies().size(), 1);
    EXPECT_EQ(target->packageProductDependencies()[0]->productName(), "CapApp-SPM");
    EXPECT_EQ(target->packageProductDependencies()[0]->packageReference(), "R1");

    ASSERT_EQ(target->buildPhases().size(), 1);
    FrameworksBuildPhase::shared_ptr frameworks = std::static_pointer_cast<FrameworksBuildPhase>(target->buildPhases()[0]);
    ASSERT_EQ(frameworks->files().size(), 1);
    BuildFile::shared_ptr buildFile = frameworks->files()[0];
    EXPECT_EQ(buildFile->fileRef(), nullptr);
    ASSERT_NE(buildFile->productRef(), nullptr);
    EXPECT_EQ(buildFile->productRef()->productName(), "CapApp-SPM");
}
