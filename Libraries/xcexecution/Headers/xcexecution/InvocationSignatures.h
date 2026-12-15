/**
  Copyright (c) 2015-present, Facebook, Inc.
  All rights reserved.

  This source code is licensed under the BSD-style license found in the
  LICENSE file in the root directory of this source tree.
 */

#ifndef __xcexecution_InvocationSignatures_h
#define __xcexecution_InvocationSignatures_h

#include <pbxbuild/Tool/Invocation.h>
#include <libutil/Filesystem.h>

#include <cstdint>
#include <cstdio>
#include <map>
#include <string>
#include <vector>

namespace xcexecution {

/*
 * A stable hash of everything that determines what an invocation does: the
 * tool, its working directory, its arguments and its environment. Any change
 * here means existing outputs cannot be reused.
 */
inline std::string
InvocationSignature(pbxbuild::Tool::Invocation const &invocation)
{
    uint64_t hash = 0xcbf29ce484222325ULL;
    auto mix = [&hash](void const *data, size_t length) {
        uint8_t const *bytes = static_cast<uint8_t const *>(data);
        for (size_t i = 0; i < length; ++i) {
            hash ^= bytes[i];
            hash *= 0x100000001b3ULL;
        }
    };
    auto mixString = [&mix](std::string const &value) {
        mix(value.data(), value.size());
        mix("\n", 1);
    };

    if (invocation.executable()) {
        if (invocation.executable()->builtin()) {
            mixString("builtin:" + *invocation.executable()->builtin());
        } else if (invocation.executable()->external()) {
            mixString("external:" + *invocation.executable()->external());
        }
    }
    mixString(invocation.workingDirectory());
    for (std::string const &argument : invocation.arguments()) {
        mixString(argument);
    }

    std::map<std::string, std::string> const environment(invocation.environment().begin(), invocation.environment().end());
    for (auto const &entry : environment) {
        mixString(entry.first);
        mixString(entry.second);
    }

    char hex[17];
    snprintf(hex, sizeof(hex), "%016llx", static_cast<unsigned long long>(hash));
    return std::string(hex);
}

/*
 * Per-target record of the command signature that produced each output.
 *
 * Modification times answer "is this output newer than its inputs"; they do
 * not answer "was it produced by this exact command". Without the signature a
 * change to a build setting (architectures, optimization level, defines...)
 * would silently reuse objects built with the previous settings. The record is
 * stored with the target's other intermediates and only consulted when the
 * timestamps already look up to date.
 *
 * Format: one "<signature>\t<output path>" line per output.
 */
class InvocationSignatures {
private:
    std::string                        _path;
    std::map<std::string, std::string> _signatures;
    bool                               _dirty = false;

public:
    void load(libutil::Filesystem *filesystem, std::string const &path)
    {
        _path = path;

        std::vector<uint8_t> contents;
        if (!filesystem->read(&contents, path)) {
            return;
        }

        std::string const text(contents.begin(), contents.end());
        size_t begin = 0;
        while (begin < text.size()) {
            size_t end = text.find('\n', begin);
            if (end == std::string::npos) {
                break;
            }
            std::string const line = text.substr(begin, end - begin);
            size_t split = line.find('\t');
            if (split != std::string::npos) {
                _signatures.insert({ line.substr(split + 1), line.substr(0, split) });
            }
            begin = end + 1;
        }
    }

public:
    bool hasSignatureFor(pbxbuild::Tool::Invocation const &invocation, std::string const &signature) const
    {
        for (std::string const &output : invocation.outputs()) {
            auto it = _signatures.find(output);
            if (it == _signatures.end() || it->second != signature) {
                return false;
            }
        }
        return true;
    }

    void record(pbxbuild::Tool::Invocation const &invocation, std::string const &signature)
    {
        for (std::string const &output : invocation.outputs()) {
            auto it = _signatures.find(output);
            if (it == _signatures.end() || it->second != signature) {
                _signatures[output] = signature;
                _dirty = true;
            }
        }
    }

    void save(libutil::Filesystem *filesystem)
    {
        if (!_dirty || _path.empty()) {
            return;
        }

        std::string text;
        for (auto const &entry : _signatures) {
            text += entry.second;
            text += '\t';
            text += entry.first;
            text += '\n';
        }
        std::vector<uint8_t> const data(text.begin(), text.end());
        filesystem->write(data, _path);
        _dirty = false;
    }
};

}

#endif  // !__xcexecution_InvocationSignatures_h
