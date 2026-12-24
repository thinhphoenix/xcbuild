/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <acdriver/Compile/AppIconSet.h>
#include <acdriver/Compile/Convert.h>
#include <acdriver/Compile/Output.h>
#include <acdriver/Result.h>
#include <graphics/Format/PNG.h>
#include <graphics/Image.h>
#include <graphics/PixelFormat.h>
#include <plist/Array.h>
#include <plist/Boolean.h>
#include <plist/Dictionary.h>
#include <plist/String.h>
#include <libutil/Filesystem.h>
#include <libutil/FSUtil.h>
#include <car/Facet.h>
#include <car/Rendition.h>
#include <car/Writer.h>
#include <car/car_format.h>

#include <algorithm>
#include <cmath>
#include <sstream>

using acdriver::Compile::AppIconSet;
using acdriver::Compile::Convert;
using acdriver::Compile::Output;
using acdriver::Result;
using graphics::Image;
using graphics::PixelFormat;
using libutil::Filesystem;
using libutil::FSUtil;

static plist::Dictionary *
IconsDictionary(plist::Dictionary *info, std::string const &key)
{
    if (auto existing = info->value<plist::Dictionary>(key)) {
        return existing;
    } else {
        auto icons = plist::Dictionary::New();
        info->set(key, std::move(icons));
        return info->value<plist::Dictionary>(key);
    }
}

static std::string
SizeSuffix(xcassets::Slot::ImageSize const &size)
{
    std::ostringstream out;
    out << size.width();
    out << "x";
    out << size.height();
    return out.str();
}

/*
 * Bilinear resize of a PNG to a generated output buffer. Keeps the source
 * color model (grayscale or RGB) and only writes alpha when the source has it.
 */
static bool
ResizePNG(
    Filesystem *filesystem,
    std::string const &path,
    size_t targetWidth,
    size_t targetHeight,
    std::vector<uint8_t> *output,
    std::string *error)
{
    std::vector<uint8_t> contents;
    if (!filesystem->read(&contents, path)) {
        *error = "unable to read PNG file";
        return false;
    }

    auto png = graphics::Format::PNG::Read(contents);
    if (!png.first) {
        *error = png.second;
        return false;
    }

    Image const &source = *png.first;
    size_t width = source.width();
    size_t height = source.height();
    if (width == 0 || height == 0) {
        *error = "empty source icon image";
        return false;
    }

    bool hasAlpha = false;
    switch (source.format().alpha()) {
        case PixelFormat::Alpha::First:
        case PixelFormat::Alpha::Last:
        case PixelFormat::Alpha::PremultipliedFirst:
        case PixelFormat::Alpha::PremultipliedLast:
            hasAlpha = true;
            break;
        default:
            break;
    }

    PixelFormat format(
        source.format().color(),
        PixelFormat::Order::Forward,
        hasAlpha ? PixelFormat::Alpha::Last : PixelFormat::Alpha::None);
    std::vector<uint8_t> pixels = PixelFormat::Convert(source.data(), source.format(), format);
    size_t bytesPerPixel = format.bytesPerPixel();
    std::vector<uint8_t> resized(targetWidth * targetHeight * bytesPerPixel, 0);

    for (size_t ty = 0; ty < targetHeight; ++ty) {
        double sy = ((static_cast<double>(ty) + 0.5) * static_cast<double>(height) / static_cast<double>(targetHeight)) - 0.5;
        sy = std::max(0.0, std::min(sy, static_cast<double>(height - 1)));
        size_t y0 = static_cast<size_t>(std::floor(sy));
        size_t y1 = std::min(y0 + 1, height - 1);
        double fy = sy - static_cast<double>(y0);

        for (size_t tx = 0; tx < targetWidth; ++tx) {
            double sx = ((static_cast<double>(tx) + 0.5) * static_cast<double>(width) / static_cast<double>(targetWidth)) - 0.5;
            sx = std::max(0.0, std::min(sx, static_cast<double>(width - 1)));
            size_t x0 = static_cast<size_t>(std::floor(sx));
            size_t x1 = std::min(x0 + 1, width - 1);
            double fx = sx - static_cast<double>(x0);

            size_t dstBase = (ty * targetWidth + tx) * bytesPerPixel;
            size_t p00 = (y0 * width + x0) * bytesPerPixel;
            size_t p10 = (y0 * width + x1) * bytesPerPixel;
            size_t p01 = (y1 * width + x0) * bytesPerPixel;
            size_t p11 = (y1 * width + x1) * bytesPerPixel;
            for (size_t c = 0; c < bytesPerPixel; ++c) {
                double top = pixels[p00 + c] * (1.0 - fx) + pixels[p10 + c] * fx;
                double bottom = pixels[p01 + c] * (1.0 - fx) + pixels[p11 + c] * fx;
                double value = top * (1.0 - fy) + bottom * fy;
                resized[dstBase + c] = static_cast<uint8_t>(std::max(0.0, std::min(255.0, std::round(value))));
            }
        }
    }

    Image result(targetWidth, targetHeight, format, resized);
    auto written = graphics::Format::PNG::Write(result);
    if (!written.first) {
        *error = written.second;
        return false;
    }

    *output = std::move(*written.first);
    return true;
}

static bool
CompileCARIcon(
    xcassets::Asset::AppIconSet const *set,
    xcassets::Asset::AppIconSet::Image const &image,
    Filesystem *filesystem,
    Output *output,
    uint16_t facetIdentifier,
    std::string *error)
{
    if (!output->car() || !image.fileName()) return true;
    std::vector<uint8_t> contents;
    std::string source = set->path() + "/" + *image.fileName();
    if (!filesystem->read(&contents, source)) { *error = "unable to read PNG file"; return false; }
    auto png = graphics::Format::PNG::Read(contents);
    if (!png.first) { *error = png.second; return false; }
    graphics::Image const &input = *png.first;
    if (input.format().color() != PixelFormat::Color::RGB) {
        *error = "app icon CAR rendition requires RGB or RGBA PNG";
        return false;
    }
    std::vector<uint8_t> pixels = PixelFormat::Convert(
        input.data(), input.format(), PixelFormat(
            PixelFormat::Color::RGB, PixelFormat::Order::Reversed,
            PixelFormat::Alpha::PremultipliedFirst));
    uint16_t appearance = car_attribute_identifier_appearance_value_any;
    if (image.appearance()) {
        if (*image.appearance() == xcassets::Asset::AppIconSet::Image::Appearance::Dark)
            appearance = car_attribute_identifier_appearance_value_dark;
        else if (*image.appearance() == xcassets::Asset::AppIconSet::Image::Appearance::Tinted)
            appearance = car_attribute_identifier_appearance_value_tinted;
    }
    car::AttributeList attributes({
        { car_attribute_identifier_identifier, facetIdentifier },
        { car_attribute_identifier_idiom, car_attribute_identifier_idiom_value_universal },
        { car_attribute_identifier_scale, 1 },
        { car_attribute_identifier_appearance, appearance },
    });
    auto data = ext::optional<car::Rendition::Data>(car::Rendition::Data(
        std::move(pixels), car::Rendition::Data::Format::PremultipliedBGRA8));
    car::Rendition rendition = car::Rendition::Create(attributes, std::move(data));
    rendition.width() = input.width();
    rendition.height() = input.height();
    rendition.scale() = 1;
    rendition.fileName() = *image.fileName();
    output->car()->addRendition(std::move(rendition));
    return true;
}

bool AppIconSet::
Compile(
    xcassets::Asset::AppIconSet const *appIconSet,
    Filesystem *filesystem,
    Output *compileOutput,
    Result *result)
{
    struct IdiomHash
    {
        std::size_t operator()(xcassets::Slot::Idiom idiom) const
        {
            return static_cast<std::size_t>(idiom);
        }
    };
    auto files = std::unordered_map<xcassets::Slot::Idiom, std::vector<std::string>, IdiomHash>();

    std::vector<xcassets::Asset::AppIconSet::Image const *> defaultImages;
    if (appIconSet->images()) {
        for (xcassets::Asset::AppIconSet::Image const &image : *appIconSet->images()) {
            if (image.isDefaultAppearance()) {
                defaultImages.push_back(&image);
            }
        }
    }

    /*
     * Xcode 14+ single-size (1024x1024 universal) app icons: synthesize the
     * legacy loose icon files as well, because iOS still reads them for the
     * home screen in addition to CFBundleIconName.
     */
    bool singleSizeIcon = false;
    if (defaultImages.size() == 1) {
        auto const *image = defaultImages.front();
        if (image->idiom().value_or(xcassets::Slot::Idiom::Universal) == xcassets::Slot::Idiom::Universal &&
            image->imageSize() &&
            image->imageSize()->width() == 1024 &&
            image->imageSize()->height() == 1024) {
            singleSizeIcon = true;
        }
    }

    /*
     * Copy the app icon images into the output.
     */
    for (xcassets::Asset::AppIconSet::Image const *imagePtr : defaultImages) {
        xcassets::Asset::AppIconSet::Image const &image = *imagePtr;

        /*
         * Verify the image has the required information.
         */
        if (image.unassigned() || !image.fileName() || !image.imageSize() || !image.scale()) {
            result->document(
                Result::Severity::Warning,
                appIconSet->path(),
                { Output::AssetReference(appIconSet) },
                "Ambiguous Content",
                "an icon in \"" + appIconSet->name().name() + "\" is unassigned");
            continue;
        }

        /*
         * Determine information about the icon image.
         */
        xcassets::Slot::ImageSize const &size = *image.imageSize();
        std::string sizeSuffix = SizeSuffix(size);

        xcassets::Slot::Scale const &scale = *image.scale();
        std::string scaleSuffix = Convert::ScaleSuffix(scale);

        xcassets::Slot::Idiom idiom = image.idiom().value_or(xcassets::Slot::Idiom::Universal);
        std::string idiomSuffix = Convert::IdiomSuffix(idiom);

        /*
         * Copy the icon image into the output.
         */
        std::string source = appIconSet->path() + "/" + *image.fileName();
        std::string destination = compileOutput->root() + "/" + appIconSet->name().name() + sizeSuffix + scaleSuffix + idiomSuffix + ".png";
        compileOutput->copies().push_back({ source, destination });
        compileOutput->outputs().push_back(destination);

        if (singleSizeIcon) {
            struct Variant {
                char const *fileName;
                size_t width;
                size_t height;
                xcassets::Slot::Idiom idiom;
                char const *iconBaseName;
            };
            Variant variants[] = {
                { "60x60@2x.png", 120, 120, xcassets::Slot::Idiom::Phone, "60x60" },
                { "60x60@3x.png", 180, 180, xcassets::Slot::Idiom::Phone, "60x60" },
                { "76x76@2x~ipad.png", 152, 152, xcassets::Slot::Idiom::Pad, "76x76" },
            };

            for (Variant const &variant : variants) {
                std::string generatedName = appIconSet->name().name() + variant.fileName;
                std::string generatedPath = compileOutput->root() + "/" + generatedName;
                std::vector<uint8_t> bytes;
                std::string error;
                if (!ResizePNG(filesystem, source, variant.width, variant.height, &bytes, &error)) {
                    result->normal(
                        Result::Severity::Error,
                        "unable to generate app icon variant: " + error,
                        source);
                    return false;
                }
                compileOutput->generated().push_back({ generatedPath, std::move(bytes) });
                compileOutput->outputs().push_back(generatedPath);
                files[variant.idiom].push_back(appIconSet->name().name() + variant.iconBaseName);
            }
        } else {
            /*
             * Add the file to the output info.
             */
            std::string name = appIconSet->name().name() + sizeSuffix;
            files[idiom].push_back(name);
        }
    }

    /* Modern single-size icons also belong in the compiled catalog. The
     * appearance attribute is part of the rendition key, so variants do not
     * collide while retaining one named AppIcon facet. */
    if (singleSizeIcon && compileOutput->car()) {
        static uint16_t nextFacetIdentifier = 0x4000;
        uint16_t facetIdentifier = ++nextFacetIdentifier;
        compileOutput->car()->addFacet(car::Facet::Create(
            appIconSet->name().name(), car::AttributeList({
                { car_attribute_identifier_identifier, facetIdentifier },
            })));
        if (appIconSet->images()) {
            for (auto const &image : *appIconSet->images()) {
                if (!image.fileName() || image.unassigned() || !image.imageSize() ||
                    image.imageSize()->width() != 1024 || image.imageSize()->height() != 1024)
                    continue;
                std::string error;
                if (!CompileCARIcon(appIconSet, image, filesystem, compileOutput, facetIdentifier, &error)) {
                    result->normal(Result::Severity::Error, "unable to compile app icon CAR rendition: " + error,
                                   appIconSet->path());
                    return false;
                }
            }
        }
    }

    /*
     * Build up the info about the icons.
     */
    if (!files.empty()) {
        compileOutput->additionalInfo()->set(
            "CFBundleIconName",
            plist::String::New(appIconSet->name().name()));
    }

    for (auto const &pair : files) {
        /*
         * Record details about the icon itself.
         */
        auto primary = plist::Dictionary::New();

        /* List the files for the icon. */
        auto iconFiles = plist::Array::New();
        std::unordered_set<std::string> seen;
        for (std::string const &file : pair.second) {
            if (seen.find(file) == seen.end()) {
                seen.insert(file);
                iconFiles->append(plist::String::New(file));
            }
        }
        primary->set("CFBundleIconFiles", std::move(iconFiles));
        primary->set("CFBundleIconName", plist::String::New(appIconSet->name().name()));

        /* Record if the icon is pre-rendered. */
        if (appIconSet->preRendered()) {
            primary->set("UIPrerenderedIcon", plist::Boolean::New(true));
        }

        /*
         * Store the icon in the additional info.
         */
        std::string idiomSuffix = Convert::IdiomSuffix(pair.first);
        plist::Dictionary *icons = IconsDictionary(compileOutput->additionalInfo(), "CFBundleIcons" + idiomSuffix);
        icons->set("CFBundlePrimaryIcon", std::move(primary));
    }

    return true;
}
