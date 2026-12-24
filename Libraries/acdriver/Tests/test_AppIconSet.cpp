/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <gtest/gtest.h>
#include <acdriver/Compile/AppIconSet.h>
#include <acdriver/Compile/Output.h>
#include <acdriver/Result.h>
#include <plist/Array.h>
#include <plist/Dictionary.h>
#include <plist/String.h>
#include <libutil/Filesystem.h>
#include <libutil/MemoryFilesystem.h>
#include <graphics/Format/PNG.h>
#include <graphics/Image.h>
#include <graphics/PixelFormat.h>

using acdriver::Compile::AppIconSet;
using acdriver::Compile::Output;
using acdriver::Result;
using libutil::Filesystem;
using libutil::MemoryFilesystem;

static std::vector<uint8_t>
Contents(std::string const &string)
{
    return std::vector<uint8_t>(string.begin(), string.end());
}

#define CONTENTS(...) Contents(#__VA_ARGS__)

static void
VerifyIcons(plist::Dictionary *info, std::string const &key, std::string const &iconName, std::vector<std::string> const &iconFiles)
{
    plist::Dictionary *icons = info->value<plist::Dictionary>(key);
    ASSERT_NE(icons, nullptr);
    EXPECT_EQ(icons->count(), 1);

    plist::Dictionary *primary = icons->value<plist::Dictionary>("CFBundlePrimaryIcon");
    ASSERT_NE(primary, nullptr);
    EXPECT_EQ(primary->count(), 2);

    plist::String *name = primary->value<plist::String>("CFBundleIconName");
    ASSERT_NE(name, nullptr);
    EXPECT_EQ(name->value(), iconName);

    plist::Array *files = primary->value<plist::Array>("CFBundleIconFiles");
    ASSERT_NE(files, nullptr);
    ASSERT_EQ(files->count(), iconFiles.size());

    for (size_t i = 0; i < files->count(); i++) {
        plist::String *first = files->value<plist::String>(i);
        ASSERT_NE(first, nullptr);
        EXPECT_EQ(first->value(), iconFiles[i]);
    }
}

TEST(AppIconSet, Compile)
{
    /* Define asset. */
    MemoryFilesystem filesystem = MemoryFilesystem({
        MemoryFilesystem::Entry::Directory("AppIcon.appiconset", {
            MemoryFilesystem::Entry::File("Contents.json", CONTENTS({
                "images" : [
                    {
                        "size" : "29x29",
                        "idiom" : "iphone",
                        "filename" : "small.png",
                        "scale" : "2x"
                    },
                    {
                        "size" : "60x60",
                        "idiom" : "iphone",
                        "filename" : "two.png",
                        "scale" : "2x"
                    },
                    {
                        "size" : "60x60",
                        "idiom" : "iphone",
                        "filename" : "three.png",
                        "scale" : "3x"
                    },
                    {
                      "size" : "76x76",
                      "idiom" : "ipad",
                      "filename" : "pad.png",
                      "scale" : "1x"
                    },
                ],
                "info" : {
                    "version" : 1,
                    "author" : "xcode"
                }
            })),
            MemoryFilesystem::Entry::File("small.png", Contents("2x")),
            MemoryFilesystem::Entry::File("two.png", Contents("2x")),
            MemoryFilesystem::Entry::File("three.png", Contents("3x")),
            MemoryFilesystem::Entry::File("pad.png", Contents("pad")),
        }),
    });

    /* Load asset. */
    auto asset = xcassets::Asset::Asset::Load(
        &filesystem,
        filesystem.path("AppIcon.appiconset"),
        { },
        xcassets::Asset::AppIconSet::Extension());
    auto appIconSet = libutil::static_unique_pointer_cast<xcassets::Asset::AppIconSet>(std::move(asset));
    ASSERT_NE(appIconSet, nullptr);
    /* Compile asset. */
    Result result;
    Output output = Output(filesystem.path("output"), Output::Format::Compiled, std::string("AppIcon"), ext::nullopt);
    ASSERT_TRUE(AppIconSet::Compile(appIconSet.get(), &filesystem, &output, &result));
    EXPECT_TRUE(result.success());

    /* Should copy images to output. */
    using Copy = std::pair<std::string, std::string>;
    EXPECT_EQ(output.copies(), std::vector<Copy>({
        { filesystem.path("AppIcon.appiconset/small.png"), filesystem.path("output/AppIcon29x29@2x.png") },
        { filesystem.path("AppIcon.appiconset/two.png"), filesystem.path("output/AppIcon60x60@2x.png") },
        { filesystem.path("AppIcon.appiconset/three.png"), filesystem.path("output/AppIcon60x60@3x.png") },
        { filesystem.path("AppIcon.appiconset/pad.png"), filesystem.path("output/AppIcon76x76~ipad.png") },
    }));

    /* Should note outputs. Only the root asset catalog is an input. */
    EXPECT_EQ(output.inputs(), std::vector<std::string>());
    EXPECT_EQ(output.outputs(), std::vector<std::string>({
        filesystem.path("output/AppIcon29x29@2x.png"),
        filesystem.path("output/AppIcon60x60@2x.png"),
        filesystem.path("output/AppIcon60x60@3x.png"),
        filesystem.path("output/AppIcon76x76~ipad.png"),
    }));

    /* Should generate additional info. */
    plist::Dictionary *info = output.additionalInfo();
    EXPECT_EQ(info->count(), 3);
    plist::String *iconName = info->value<plist::String>("CFBundleIconName");
    ASSERT_NE(iconName, nullptr);
    EXPECT_EQ(iconName->value(), "AppIcon");
    VerifyIcons(info, "CFBundleIcons", "AppIcon", { "AppIcon29x29", "AppIcon60x60" });
    VerifyIcons(info, "CFBundleIcons~ipad", "AppIcon", { "AppIcon76x76" });
}

TEST(AppIconSet, CompileSingleSizeModern)
{
    /* A valid tiny PNG stands in for the 1024px source. */
    std::vector<uint8_t> pixels(2 * 2 * 3, 0x80);
    graphics::Image image(2, 2, graphics::PixelFormat(
        graphics::PixelFormat::Color::RGB,
        graphics::PixelFormat::Order::Forward,
        graphics::PixelFormat::Alpha::None), pixels);
    auto png = graphics::Format::PNG::Write(image);
    ASSERT_TRUE(static_cast<bool>(png.first));

    MemoryFilesystem filesystem = MemoryFilesystem({
        MemoryFilesystem::Entry::Directory("AppIcon.appiconset", {
            MemoryFilesystem::Entry::File("Contents.json", CONTENTS({
                "images" : [
                    {
                        "filename" : "icon.png",
                        "idiom" : "universal",
                        "platform" : "ios",
                        "size" : "1024x1024"
                    },
                    {
                        "filename" : "icon-dark.png",
                        "idiom" : "universal",
                        "platform" : "ios",
                        "size" : "1024x1024",
                        "appearances" : [
                            { "appearance" : "luminosity", "value" : "dark" }
                        ]
                    },
                    {
                        "filename" : "icon-tinted.png",
                        "idiom" : "universal",
                        "platform" : "ios",
                        "size" : "1024x1024",
                        "appearances" : [
                            { "appearance" : "luminosity", "value" : "tinted" }
                        ]
                    }
                ],
                "info" : { "version" : 1, "author" : "xcode" }
            })),
            MemoryFilesystem::Entry::File("icon.png", *png.first),
            MemoryFilesystem::Entry::File("icon-dark.png", *png.first),
            MemoryFilesystem::Entry::File("icon-tinted.png", *png.first),
        }),
    });

    auto asset = xcassets::Asset::Asset::Load(
        &filesystem,
        filesystem.path("AppIcon.appiconset"),
        { },
        xcassets::Asset::AppIconSet::Extension());
    auto appIconSet = libutil::static_unique_pointer_cast<xcassets::Asset::AppIconSet>(std::move(asset));
    ASSERT_NE(appIconSet, nullptr);
    ASSERT_TRUE(appIconSet->images());
    ASSERT_EQ(appIconSet->images()->size(), 3u);
    EXPECT_TRUE((*appIconSet->images())[0].isDefaultAppearance());
    ASSERT_TRUE((*appIconSet->images())[1].appearance());
    EXPECT_EQ(*(*appIconSet->images())[1].appearance(), xcassets::Asset::AppIconSet::Image::Appearance::Dark);
    ASSERT_TRUE((*appIconSet->images())[2].appearance());
    EXPECT_EQ(*(*appIconSet->images())[2].appearance(), xcassets::Asset::AppIconSet::Image::Appearance::Tinted);

    Result result;
    Output output = Output(filesystem.path("output"), Output::Format::Compiled, std::string("AppIcon"), ext::nullopt);
    ASSERT_TRUE(AppIconSet::Compile(appIconSet.get(), &filesystem, &output, &result));
    EXPECT_TRUE(result.success());

    /* Only the default appearance is compiled as the primary icon. */
    ASSERT_EQ(output.copies().size(), 1);
    EXPECT_EQ(output.copies()[0].first, filesystem.path("AppIcon.appiconset/icon.png"));
    EXPECT_EQ(output.copies()[0].second, filesystem.path("output/AppIcon1024x1024.png"));

    ASSERT_EQ(output.generated().size(), 3);
    EXPECT_EQ(output.generated()[0].first, filesystem.path("output/AppIcon60x60@2x.png"));
    EXPECT_EQ(output.generated()[1].first, filesystem.path("output/AppIcon60x60@3x.png"));
    EXPECT_EQ(output.generated()[2].first, filesystem.path("output/AppIcon76x76@2x~ipad.png"));

    plist::Dictionary *info = output.additionalInfo();
    plist::String *iconName = info->value<plist::String>("CFBundleIconName");
    ASSERT_NE(iconName, nullptr);
    EXPECT_EQ(iconName->value(), "AppIcon");
    VerifyIcons(info, "CFBundleIcons", "AppIcon", { "AppIcon60x60" });
    VerifyIcons(info, "CFBundleIcons~ipad", "AppIcon", { "AppIcon76x76" });
}
