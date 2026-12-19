/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <gtest/gtest.h>
#include <pbxsetting/Setting.h>

using pbxsetting::Setting;
using pbxsetting::Value;

TEST(Setting, Parse)
{
    ext::optional<Setting> invalid1 = Setting::Parse("NAME_ONLY");
    EXPECT_EQ(invalid1, ext::nullopt);

    ext::optional<Setting> invalid2 = Setting::Parse("MISSING_EQUALS $(VALUE)");
    EXPECT_EQ(invalid2, ext::nullopt);

    ext::optional<Setting> invalid3 = Setting::Parse("CONDITION_WITHOUT_VALUE[arch=arch]");
    EXPECT_EQ(invalid3, ext::nullopt);

    ext::optional<Setting> invalid4 = Setting::Parse("CONDITION_VALUE_MISSING_EQUALS[arch=arch] VALUE");
    EXPECT_EQ(invalid4, ext::nullopt);

    ext::optional<Setting> basic = Setting::Parse("OTHER_CFLAGS = -Werror");
    EXPECT_NE(basic, ext::nullopt);
    EXPECT_EQ(basic->name(), "OTHER_CFLAGS");
    EXPECT_EQ(basic->value(), Value::Parse("-Werror"));
    EXPECT_EQ(basic->condition().values().size(), 0);

    ext::optional<Setting> empty = Setting::Parse("CUSTOM = ");
    EXPECT_NE(empty, ext::nullopt);
    EXPECT_EQ(empty->name(), "CUSTOM");
    EXPECT_EQ(empty->value(), Value::Parse(""));
    EXPECT_EQ(empty->condition().values().size(), 0);

    ext::optional<Setting> spacing = Setting::Parse("  SETTING   =    ");
    EXPECT_NE(spacing, ext::nullopt);
    EXPECT_EQ(spacing->name(), "SETTING");
    EXPECT_EQ(spacing->value(), Value::Parse(""));
    EXPECT_EQ(spacing->condition().values().size(), 0);

    ext::optional<Setting> var = Setting::Parse("WITH_VAR = $(inherited) $(SETTING)");
    EXPECT_NE(var, ext::nullopt);
    EXPECT_EQ(var->name(), "WITH_VAR");
    EXPECT_EQ(var->value(), Value::Parse("$(inherited) $(SETTING)"));
    EXPECT_EQ(var->condition().values().size(), 0);

    ext::optional<Setting> var2 = Setting::Parse("WITH_VAR = ${inherited} ${SETTING}");
    EXPECT_NE(var2, ext::nullopt);
    EXPECT_EQ(var2->name(), "WITH_VAR");
    EXPECT_EQ(var2->value(), Value::Parse("${inherited} ${SETTING}"));
    EXPECT_EQ(var2->condition().values().size(), 0);

    ext::optional<Setting> nested = Setting::Parse("WITH_VAR = $(VALUE_$(SETTING))");
    EXPECT_NE(nested, ext::nullopt);
    EXPECT_EQ(nested->name(), "WITH_VAR");
    EXPECT_EQ(nested->value(), Value::Parse("$(VALUE_$(SETTING))"));
    EXPECT_EQ(nested->condition().values().size(), 0);

    ext::optional<Setting> cond = Setting::Parse("CONDITION[arch=*] = value");
    EXPECT_NE(cond, ext::nullopt);
    EXPECT_EQ(cond->name(), "CONDITION");
    EXPECT_EQ(cond->value(), Value::Parse("value"));
    ASSERT_EQ(cond->condition().values().size(), 1);
    ASSERT_NE(cond->condition().values().find("arch"), cond->condition().values().end());
    EXPECT_EQ(cond->condition().values().find("arch")->second, "*");

    ext::optional<Setting> cond2 = Setting::Parse("CONDITION[arch=*][sdk=*some*] = value");
    EXPECT_NE(cond2, ext::nullopt);
    EXPECT_EQ(cond2->name(), "CONDITION");
    EXPECT_EQ(cond2->value(), Value::Parse("value"));
    ASSERT_EQ(cond2->condition().values().size(), 2);
    ASSERT_NE(cond2->condition().values().find("arch"), cond2->condition().values().end());
    EXPECT_EQ(cond2->condition().values().find("arch")->second, "*");
    ASSERT_NE(cond2->condition().values().find("sdk"), cond2->condition().values().end());
    EXPECT_EQ(cond2->condition().values().find("sdk")->second, "*some*");

    ext::optional<Setting> altcond2 = Setting::Parse("CONDITION[arch=*,sdk=ansdk*] = value");
    EXPECT_NE(altcond2, ext::nullopt);
    EXPECT_EQ(altcond2->name(), "CONDITION");
    EXPECT_EQ(altcond2->value(), Value::Parse("value"));
    ASSERT_EQ(altcond2->condition().values().size(), 2);
    ASSERT_NE(altcond2->condition().values().find("arch"), altcond2->condition().values().end());
    EXPECT_EQ(altcond2->condition().values().find("arch")->second, "*");
    ASSERT_NE(altcond2->condition().values().find("sdk"), altcond2->condition().values().end());
    EXPECT_EQ(altcond2->condition().values().find("sdk")->second, "ansdk*");
}

TEST(Setting, SplitName)
{
    std::pair<std::string, pbxsetting::Condition> plain = Setting::SplitName("OTHER_CFLAGS");
    EXPECT_EQ(plain.first, "OTHER_CFLAGS");
    EXPECT_EQ(plain.second.values().size(), 0);

    std::pair<std::string, pbxsetting::Condition> conditional = Setting::SplitName("FRAMEWORK_SEARCH_PATHS[sdk=iphoneos*,arch=arm64]");
    EXPECT_EQ(conditional.first, "FRAMEWORK_SEARCH_PATHS");
    ASSERT_EQ(conditional.second.values().size(), 2);
    ASSERT_NE(conditional.second.values().find("sdk"), conditional.second.values().end());
    EXPECT_EQ(conditional.second.values().find("sdk")->second, "iphoneos*");
    ASSERT_NE(conditional.second.values().find("arch"), conditional.second.values().end());
    EXPECT_EQ(conditional.second.values().find("arch")->second, "arm64");
}

TEST(Setting, ParseBracketsInValue)
{
    /*
     * Condition brackets only appear in the name. Bracketed text in the value
     * is literal: CocoaPods generates values such as
     * `-DWORKLETS_FEATURE_FLAGS="[A:false][B:true]"`, and treating that as a
     * condition used to swallow the surrounding flags.
     */
    std::string const line = "OTHER_CFLAGS = $(inherited) -fmodule-map-file=\"${PODS_ROOT}/Headers/Public/ReactCodegen/ReactCodegen.modulemap\" $(inherited) -DWORKLETS_FEATURE_FLAGS=\"[RUNTIME_TEST_FLAG:false][IOS_DYNAMIC_FRAMERATE_ENABLED:true]\" -DWORKLETS_VERSION=0.13.0 \"-fmodule-map-file=$(PODS_ROOT)/React-Core-prebuilt/Headers/module.modulemap\"";

    ext::optional<Setting> quoting = Setting::Parse(line);
    ASSERT_NE(quoting, ext::nullopt);
    EXPECT_EQ(quoting->name(), "OTHER_CFLAGS");
    EXPECT_EQ(quoting->condition().values().size(), 0);
    /* `${VAR}` normalizes to `$(VAR)`, so compare against a parsed value. */
    EXPECT_EQ(quoting->value(), Value::Parse("$(inherited) -fmodule-map-file=\"$(PODS_ROOT)/Headers/Public/ReactCodegen/ReactCodegen.modulemap\" $(inherited) -DWORKLETS_FEATURE_FLAGS=\"[RUNTIME_TEST_FLAG:false][IOS_DYNAMIC_FRAMERATE_ENABLED:true]\" -DWORKLETS_VERSION=0.13.0 \"-fmodule-map-file=$(PODS_ROOT)/React-Core-prebuilt/Headers/module.modulemap\""));

    /* An unquoted bracket in the value is literal as well, equals signs included. */
    ext::optional<Setting> bare = Setting::Parse("FLAGS = -DA=[1,2] -DB=3");
    ASSERT_NE(bare, ext::nullopt);
    EXPECT_EQ(bare->name(), "FLAGS");
    EXPECT_EQ(bare->condition().values().size(), 0);
    EXPECT_EQ(bare->value().raw(), "-DA=[1,2] -DB=3");

    /* Conditions before the assignment still work alongside bracketed values. */
    ext::optional<Setting> both = Setting::Parse("OTHER_CFLAGS[config=*Debug*] = -DFEATURES=\"[A:false][B:true]\"");
    ASSERT_NE(both, ext::nullopt);
    EXPECT_EQ(both->name(), "OTHER_CFLAGS");
    EXPECT_EQ(both->value().raw(), "-DFEATURES=\"[A:false][B:true]\"");
    ASSERT_EQ(both->condition().values().size(), 1);
    ASSERT_NE(both->condition().values().find("config"), both->condition().values().end());
    EXPECT_EQ(both->condition().values().find("config")->second, "*Debug*");
}
