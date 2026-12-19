---
title: FAQ
description: "Common questions about building iOS apps without a Mac on Windows, Linux or WSL with xcbuild."
---

# FAQ

<script type="application/ld+json">
{
  "@context": "https://schema.org",
  "@type": "FAQPage",
  "mainEntity": [
    {
      "@type": "Question",
      "name": "Can I build iOS apps on Windows without a Mac?",
      "acceptedAnswer": {
        "@type": "Answer",
        "text": "Yes, with xcbuild inside WSL2. xcbuild is an Xcode-compatible build system that replaces xcodebuild, so an existing .xcodeproj or .xcworkspace builds on Linux/WSL. Only the iOS Simulator and on-device debugging need macOS; you install the built app by sideloading the signed IPA."
      }
    },
    {
      "@type": "Question",
      "name": "Does xcbuild work on Linux?",
      "acceptedAnswer": {
        "@type": "Answer",
        "text": "Yes. It is developed against WSL2 with Arch Linux, and any Linux distribution with clang, lld, CMake, Ninja and the Rust toolchain works. Build inside the Linux filesystem, not on /mnt/c."
      }
    },
    {
      "@type": "Question",
      "name": "Do I need to install Xcode?",
      "acceptedAnswer": {
        "@type": "Answer",
        "text": "No Xcode installation and no Mac are needed. You download an Xcode .xip with your Apple ID once, and xcbuild's SDK extractor pulls the SDK headers, .tbd stubs and specs out of it. Apple does not allow redistributing the SDK, so you must download it yourself."
      }
    },
    {
      "@type": "Question",
      "name": "Which project types are supported?",
      "acceptedAnswer": {
        "@type": "Answer",
        "text": "Objective-C, C and C++, Swift/SwiftUI/UIKit, React Native and Expo (an Expo SDK 58 / RN 0.88 app is verified end to end), Capacitor, and Flutter in Debug configuration. Swift Package Manager support is limited, and pure-SPM projects are not fully supported."
      }
    },
    {
      "@type": "Question",
      "name": "Can it sign apps and create an IPA?",
      "acceptedAnswer": {
        "@type": "Answer",
        "text": "Yes. xcbuild archives and exports a signed .ipa: ad-hoc or with a .p12 certificate and a provisioning profile via environment variables or ExportOptions.plist. The Rust codesign implementation handles entitlements, CMS signatures and CodeResources."
      }
    },
    {
      "@type": "Question",
      "name": "Is xcbuild free?",
      "acceptedAnswer": {
        "@type": "Answer",
        "text": "Yes, it is open source under the BSD license, as a fork of Facebook's xcbuild."
      }
    },
    {
      "@type": "Question",
      "name": "Can I run the iOS Simulator with it?",
      "acceptedAnswer": {
        "@type": "Answer",
        "text": "No. The iOS Simulator requires macOS. xcbuild builds for the device SDK, and you can inspect simulator SDKs with -showsdks, but there is no simulator run/test."
      }
    },
    {
      "@type": "Question",
      "name": "How do I install xcbuild?",
      "acceptedAnswer": {
        "@type": "Answer",
        "text": "Linux/WSL: curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash. Windows (Scoop launcher, after the Linux side): irm https://xcbuild.chila.io.vn/install.ps1 | iex."
      }
    }
  ]
}
</script>

<script type="application/ld+json">
{
  "@context": "https://schema.org",
  "@type": "SoftwareApplication",
  "name": "xcbuild",
  "description": "Xcode-compatible build system for iOS projects on Linux and WSL: builds .xcodeproj/.xcworkspace to .app and signed .ipa without a Mac.",
  "url": "https://xcbuild.chila.io.vn/",
  "applicationCategory": "DeveloperApplication",
  "operatingSystem": "Windows, Linux, macOS",
  "license": "https://opensource.org/licenses/BSD-3-Clause",
  "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
  "sameAs": ["https://github.com/thinhphoenix/xcbuild"]
}
</script>

## Can I build iOS apps on Windows without a Mac?

Yes, with xcbuild inside WSL2. xcbuild is an Xcode-compatible build system that
replaces `xcodebuild`, so an existing `.xcodeproj` or `.xcworkspace` builds on
Linux/WSL. Only the iOS Simulator and on-device debugging need macOS; you
install the built app by sideloading the signed IPA.

## Does xcbuild work on Linux?

Yes. It is developed against WSL2 with Arch Linux, and any Linux distribution
with clang, lld, CMake, Ninja and the Rust toolchain works. Build inside the
Linux filesystem, not on `/mnt/c`.

## Do I need to install Xcode?

No Xcode installation and no Mac are needed. You download an Xcode `.xip`
with your Apple ID once, and xcbuild's SDK extractor pulls the SDK headers,
`.tbd` stubs and specs out of it. Apple does not allow redistributing the SDK,
so you must download it yourself.

## Which project types are supported?

Objective-C, C and C++, Swift/SwiftUI/UIKit, React Native and Expo (an Expo
SDK 58 / RN 0.88 app is verified end to end), Capacitor, and Flutter in Debug
configuration. Swift Package Manager support is limited, and pure-SPM
projects are not fully supported.

## Can it sign apps and create an IPA?

Yes. xcbuild archives and exports a signed `.ipa`: ad-hoc or with a `.p12`
certificate and a provisioning profile via environment variables or
`ExportOptions.plist`. The Rust `codesign` implementation handles
entitlements, CMS signatures and CodeResources.

## Is xcbuild free?

Yes, it is open source under the BSD license, as a fork of Facebook's xcbuild.

## Can I run the iOS Simulator with it?

No. The iOS Simulator requires macOS. xcbuild builds for the device SDK, and
you can inspect simulator SDKs with `-showsdks`, but there is no simulator
run/test.

## How do I install xcbuild?

Linux/WSL:
`curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash`.
Windows (Scoop launcher, after the Linux side):
`irm https://xcbuild.chila.io.vn/install.ps1 | iex`.
