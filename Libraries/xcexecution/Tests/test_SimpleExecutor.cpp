/**
 Copyright (c) 2015-present, Facebook, Inc.
 All rights reserved.

 This source code is licensed under the BSD-style license found in the
 LICENSE file in the root directory of this source tree.
 */

#include <gtest/gtest.h>
#include <xcexecution/SimpleExecutor.h>
#include <xcformatter/NullFormatter.h>
#include <pbxbuild/Tool/Invocation.h>
#include <builtin/Driver.h>
#include <builtin/Registry.h>
#include <process/MemoryContext.h>
#include <process/MemoryLauncher.h>
#include <libutil/MemoryFilesystem.h>

using xcexecution::SimpleExecutor;
using libutil::Filesystem;
using libutil::MemoryFilesystem;

class Driver : public builtin::Driver {
public:
    using Impl = std::function<int(process::Context const *processContext, Filesystem *filesystem)>;

private:
    std::string _name;
    Impl        _impl;

public:
    Driver(std::string const &name, Impl const &impl) :
        _name(name),
        _impl(impl)
    {
    }

public:
    virtual std::string name()
    { return _name; }

public:
    virtual int run(process::Context const *processContext, Filesystem *filesystem)
    { return _impl(processContext, filesystem); }
};

TEST(SimpleExecutor, PropagateToolResult)
{
    /* Create in-memory execution environment. */
    auto filesystem = MemoryFilesystem({
        MemoryFilesystem::Entry::File("fail-tool", std::vector<uint8_t>()),
        MemoryFilesystem::Entry::File("success-tool", std::vector<uint8_t>()),
    });

    auto launcher = process::MemoryLauncher({
        { filesystem.path("fail-tool"), [](Filesystem *filesystem, process::Context const *context) -> ext::optional<int> {
            return 1;
        } },
        { filesystem.path("success-tool"), [](Filesystem *filesystem, process::Context const *context) -> ext::optional<int> {
            return 0;
        } },
    });

    auto registry = builtin::Registry::Create({
        std::static_pointer_cast<builtin::Driver>(std::make_shared<Driver>("builtin-fail", [](process::Context const *context, Filesystem *filesystem) -> int {
            return 1;
        })),
        std::static_pointer_cast<builtin::Driver>(std::make_shared<Driver>("builtin-success", [](process::Context const *context, Filesystem *filesystem) -> int {
            return 0;
        })),
    });

    auto context = process::MemoryContext(
        "",
        filesystem.path(""),
        std::vector<std::string>(),
        std::unordered_map<std::string, std::string>());

    /* Create invocations to execute. */
    auto builtinSuccess = pbxbuild::Tool::Invocation();
    builtinSuccess.executable() = pbxbuild::Tool::Invocation::Executable::Builtin("builtin-success");
    auto builtinFail = pbxbuild::Tool::Invocation();
    builtinFail.executable() = pbxbuild::Tool::Invocation::Executable::Builtin("builtin-fail");

    auto externalSuccess = pbxbuild::Tool::Invocation();
    externalSuccess.executable() = pbxbuild::Tool::Invocation::Executable::External("success-tool");
    auto externalFail = pbxbuild::Tool::Invocation();
    externalFail.executable() = pbxbuild::Tool::Invocation::Executable::External("fail-tool");

    /* Create test executor. */
    auto formatter = xcformatter::NullFormatter::Create();
    std::vector<std::string> const executablePaths = { filesystem.path("") };
    SimpleExecutor executor = SimpleExecutor(formatter, false, registry);

    /* Succeed if all tools succeed. */
    auto success = executor.performInvocations(
        &context,
        &launcher,
        &filesystem,
        executablePaths,
        {
            builtinSuccess,
            externalSuccess,
        },
        false);
    ASSERT_TRUE(success.first);
    EXPECT_EQ(success.second.size(), 0);

    /* Fail if a tool fails. */
    auto fail1 = executor.performInvocations(
        &context,
        &launcher,
        &filesystem,
        executablePaths,
        {
            externalFail,
            builtinSuccess,
            externalSuccess,
        },
        false);
    ASSERT_FALSE(fail1.first);
    EXPECT_EQ(fail1.second.size(), 1);

    /* Fail if a tool fails, even if not first. */
    auto fail2 = executor.performInvocations(
        &context,
        &launcher,
        &filesystem,
        executablePaths,
        {
            builtinSuccess,
            builtinFail,
            externalSuccess,
            externalFail,
        },
        false);
    ASSERT_FALSE(fail2.first);
    EXPECT_EQ(fail2.second.size(), 1);
}

#if !defined(_WIN32)

#include <xcexecution/InvocationSignatures.h>

#include <cstdlib>
#include <unistd.h>

namespace {

/*
 * A real filesystem directory for tests that need genuine modification times
 * (the incremental checks use stat(2), which the in-memory filesystem does not
 * provide).
 */
class TemporaryDirectory {
public:
    TemporaryDirectory()
    {
        char const *base = std::getenv("TMPDIR");
        std::string pattern = std::string(base != nullptr && base[0] != '\0' ? base : "/tmp") + "/xcbuild-test-XXXXXX";
        std::vector<char> buffer(pattern.begin(), pattern.end());
        buffer.push_back('\0');

        char *created = mkdtemp(buffer.data());
        _path = (created != nullptr ? std::string(created) : std::string());
    }

    ~TemporaryDirectory()
    {
        if (!_path.empty()) {
            libutil::Filesystem::GetDefaultUNSAFE()->removeDirectory(_path, true);
        }
    }

public:
    std::string const &path() const
    { return _path; }

private:
    std::string _path;
};

class EnvironmentVariable {
public:
    EnvironmentVariable(std::string const &name, std::string const &value) : _name(name)
    { setenv(_name.c_str(), value.c_str(), 1); }

    ~EnvironmentVariable()
    { unsetenv(_name.c_str()); }

private:
    std::string _name;
};

}

TEST(SimpleExecutor, InvocationSignatureTracksCommand)
{
    auto invocation = pbxbuild::Tool::Invocation();
    invocation.executable() = pbxbuild::Tool::Invocation::Executable::Builtin("builtin-tool");
    invocation.workingDirectory() = "/project";
    invocation.arguments() = { "-c", "source.c" };

    std::string const base = xcexecution::InvocationSignature(invocation);
    EXPECT_EQ(base, xcexecution::InvocationSignature(invocation));

    /* Every part of the command affects the signature. */
    auto differentArgument = invocation;
    differentArgument.arguments() = { "-c", "other.c" };
    EXPECT_NE(base, xcexecution::InvocationSignature(differentArgument));

    auto differentWorkingDirectory = invocation;
    differentWorkingDirectory.workingDirectory() = "/other";
    EXPECT_NE(base, xcexecution::InvocationSignature(differentWorkingDirectory));

    auto differentEnvironment = invocation;
    differentEnvironment.environment() = { { "OTHER_SWIFT_FLAGS", "-Ox" } };
    EXPECT_NE(base, xcexecution::InvocationSignature(differentEnvironment));

    auto differentTool = invocation;
    differentTool.executable() = pbxbuild::Tool::Invocation::Executable::External("/usr/bin/clang");
    EXPECT_NE(base, xcexecution::InvocationSignature(differentTool));
}

TEST(SimpleExecutor, InvocationSignaturesPersist)
{
    libutil::Filesystem *filesystem = libutil::Filesystem::GetDefaultUNSAFE();
    TemporaryDirectory temporaryDirectory;
    ASSERT_FALSE(temporaryDirectory.path().empty());

    auto invocation = pbxbuild::Tool::Invocation();
    invocation.executable() = pbxbuild::Tool::Invocation::Executable::Builtin("builtin-tool");
    invocation.outputs() = { temporaryDirectory.path() + "/output.o" };

    std::string const path = temporaryDirectory.path() + "/signatures";

    xcexecution::InvocationSignatures signatures;
    signatures.load(filesystem, path);
    EXPECT_FALSE(signatures.hasSignatureFor(invocation, "aaaa"));

    signatures.record(invocation, "aaaa");
    signatures.save(filesystem);

    xcexecution::InvocationSignatures reloaded;
    reloaded.load(filesystem, path);
    EXPECT_TRUE(reloaded.hasSignatureFor(invocation, "aaaa"));
    EXPECT_FALSE(reloaded.hasSignatureFor(invocation, "bbbb"));
}

TEST(SimpleExecutor, SkipsUpToDateInvocations)
{
    libutil::Filesystem *filesystem = libutil::Filesystem::GetDefaultUNSAFE();
    TemporaryDirectory temporaryDirectory;
    ASSERT_FALSE(temporaryDirectory.path().empty());

    std::string const input = temporaryDirectory.path() + "/input.txt";
    std::string const output = temporaryDirectory.path() + "/output.txt";
    std::string const signaturesPath = temporaryDirectory.path() + "/signatures";

    std::vector<uint8_t> const inputContents = { 'i' };
    ASSERT_TRUE(filesystem->write(inputContents, input));

    int runs = 0;
    auto registry = builtin::Registry::Create({
        std::static_pointer_cast<builtin::Driver>(std::make_shared<Driver>("builtin-write-output", [&runs, output](process::Context const *context, Filesystem *filesystem) -> int {
            runs += 1;
            std::vector<uint8_t> const contents = { 'o' };
            return filesystem->write(contents, output) ? 0 : 1;
        })),
    });

    auto invocation = pbxbuild::Tool::Invocation();
    invocation.executable() = pbxbuild::Tool::Invocation::Executable::Builtin("builtin-write-output");
    invocation.workingDirectory() = temporaryDirectory.path();
    invocation.inputs() = { input };
    invocation.outputs() = { output };
    invocation.arguments() = { "--first" };

    auto context = process::MemoryContext(
        "",
        temporaryDirectory.path(),
        std::vector<std::string>(),
        std::unordered_map<std::string, std::string>());
    auto launcher = process::MemoryLauncher({});
    auto formatter = xcformatter::NullFormatter::Create();
    std::vector<std::string> const executablePaths = {};

    SimpleExecutor executor = SimpleExecutor(formatter, false, registry);

    /* Missing output: must run, and record its signature. */
    xcexecution::InvocationSignatures signatures;
    signatures.load(filesystem, signaturesPath);
    auto first = executor.performInvocations(&context, &launcher, filesystem, executablePaths, { invocation }, false, &signatures);
    ASSERT_TRUE(first.first);
    EXPECT_EQ(runs, 1);
    signatures.save(filesystem);

    /* Output current and command unchanged: must be skipped. */
    xcexecution::InvocationSignatures reloaded;
    reloaded.load(filesystem, signaturesPath);
    auto second = executor.performInvocations(&context, &launcher, filesystem, executablePaths, { invocation }, false, &reloaded);
    ASSERT_TRUE(second.first);
    EXPECT_EQ(runs, 1);

    /* Different command line: must run even though the output exists. */
    invocation.arguments() = { "--second" };
    auto third = executor.performInvocations(&context, &launcher, filesystem, executablePaths, { invocation }, false, &reloaded);
    ASSERT_TRUE(third.first);
    EXPECT_EQ(runs, 2);

    /* Removed output: must run. */
    ASSERT_TRUE(filesystem->removeFile(output));
    auto fourth = executor.performInvocations(&context, &launcher, filesystem, executablePaths, { invocation }, false, &reloaded);
    ASSERT_TRUE(fourth.first);
    EXPECT_EQ(runs, 3);

    /* Newer input: must run. */
    std::vector<uint8_t> const newInputContents = { 'j' };
    ASSERT_TRUE(filesystem->write(newInputContents, input));
    auto fifth = executor.performInvocations(&context, &launcher, filesystem, executablePaths, { invocation }, false, &reloaded);
    ASSERT_TRUE(fifth.first);
    EXPECT_EQ(runs, 4);

    /* Disabled incremental builds always run. */
    EnvironmentVariable const disabled("XCBUILD_INCREMENTAL", "0");
    auto sixth = executor.performInvocations(&context, &launcher, filesystem, executablePaths, { invocation }, false, &reloaded);
    ASSERT_TRUE(sixth.first);
    EXPECT_EQ(runs, 5);
}

#endif


