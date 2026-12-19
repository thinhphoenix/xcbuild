/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <pbxsetting/Setting.h>
#include <pbxsetting/Condition.h>
#include <libutil/Base.h>

using pbxsetting::Setting;
using pbxsetting::Condition;
using pbxsetting::Value;

Setting::
Setting(std::string const &name, Condition const &condition, Value const &value) :
    _name(name),
    _condition(condition),
    _value(value)
{
}

Setting::
~Setting()
{
}

bool Setting::
match(std::string const &name, Condition const &condition) const
{
    return _name == name && _condition.match(condition);
}

Setting Setting::
Create(std::string const &key, Value const &value)
{
    return Setting(key, Condition::Empty(), value);
}

Setting Setting::
Create(std::string const &key, std::string const &value)
{
    return Setting(key, Condition::Empty(), Value::String(value));
}

ext::optional<Setting> Setting::
Parse(std::string const &string)
{
    /*
     * Find the assignment. A condition in the name can contain an equals sign
     * (`OTHER_CFLAGS[config=Debug] = ...`), so only an equals sign outside of
     * a `[...]` group separates the name from the value. Brackets *in* the
     * value are literal text: generated xcconfigs contain values such as
     * `-DFEATURE_FLAGS="[A:false][B:true]"`, which must not be mistaken for
     * conditions.
     */
    size_t equal = std::string::npos;
    size_t offset = 0;
    while (offset < string.size()) {
        char character = string[offset];
        if (character == '[') {
            size_t close = string.find(']', offset);
            if (close == std::string::npos) {
                break;
            }
            offset = close + 1;
            continue;
        }
        if (character == '=') {
            equal = offset;
            break;
        }
        ++offset;
    }

    /*
     * No equals is not a valid setting.
     */
    if (equal == std::string::npos) {
        return ext::nullopt;
    }

    std::string name = string.substr(0, equal);
    std::string value = string.substr(equal + 1);

    std::pair<std::string, Condition> split = SplitName(name);
    libutil::trim(value);

    return Setting(split.first, split.second, Value::Parse(value));
}

std::pair<std::string, Condition> Setting::
SplitName(std::string const &name)
{
    /*
     * Parse the conditions in the name: one or more `[key=value,...]` groups
     * between the setting name and the assignment.
     */
    std::unordered_map<std::string, std::string> conditions;

    std::string base = name;
    size_t open = base.find('[');
    if (open != std::string::npos) {
        size_t position = open;
        while (position < base.size()) {
            size_t close = base.find(']', position);
            if (close == std::string::npos) {
                break;
            }

            std::string group = base.substr(position + 1, close - position - 1);
            size_t begin = 0;
            while (begin <= group.size()) {
                size_t end = group.find(',', begin);
                std::string entry = group.substr(begin, end == std::string::npos ? std::string::npos : end - begin);

                size_t split = entry.find('=');
                if (split != std::string::npos) {
                    std::string key = entry.substr(0, split);
                    std::string conditionValue = entry.substr(split + 1);
                    libutil::trim(key);
                    libutil::trim(conditionValue);
                    conditions.insert({ key, conditionValue });
                }

                if (end == std::string::npos) {
                    break;
                }
                begin = end + 1;
            }

            position = close + 1;
        }

        base = base.substr(0, open);
    }

    libutil::trim(base);

    return std::make_pair(base, Condition(conditions));
}

Setting Setting::
Parse(std::string const &key, std::string const &value)
{
    return Setting(key, Condition::Empty(), Value::Parse(value));
}
