#!/usr/bin/env python3
"""Write a shared App.xcscheme for the generated Capacitor iOS project.

Capacitor's template ships no shared scheme, and xcbuild requires a
scheme to build a workspace (Xcode auto-creates this file when opening
the project; on Linux we generate it deterministically instead).
"""
import pathlib
import re
import sys

root = pathlib.Path(__file__).resolve().parent
proj = root / "ios/App/App.xcodeproj/project.pbxproj"
text = proj.read_text()
m = re.search(r"([0-9A-Fa-f]{24}) /\* App \*/ = \{\s*isa = PBXNativeTarget;", text)
if not m:
    print("error: App target not found in project.pbxproj", file=sys.stderr)
    sys.exit(1)
tid = m.group(1)

def buildable_ref(indent):
    lines = [
        f'{indent}<BuildableReference',
        f'{indent}   BuildableIdentifier = "primary"',
        f'{indent}   BlueprintIdentifier = "{tid}"',
        f'{indent}   BuildableName = "App.app"',
        f'{indent}   BlueprintName = "App"',
        f'{indent}   ReferencedContainer = "container:App.xcodeproj">',
        f'{indent}</BuildableReference>',
    ]
    return "\n".join(lines)

ref_top = buildable_ref("            ")
ref_nested = buildable_ref("         ")

scheme = f'''<?xml version="1.0" encoding="UTF-8"?>
<Scheme LastUpgradeVersion = "1600" version = "1.7">
   <BuildAction
      parallelizeBuildables = "YES"
      buildImplicitDependencies = "YES">
      <BuildActionEntries>
         <BuildActionEntry
            buildForTesting = "YES"
            buildForRunning = "YES"
            buildForProfiling = "YES"
            buildForArchiving = "YES"
            buildForAnalyzing = "YES">
{ref_top}
         </BuildActionEntry>
      </BuildActionEntries>
   </BuildAction>
   <TestAction
      selectedDebuggerIdentifier = "Xcode.DebuggerFoundation.Debugger.LLDB"
      selectedLauncherIdentifier = "Xcode.DebuggerFoundation.Launcher.LLDB"
      shouldUseLaunchSchemeArgsEnv = "YES">
      <Testables>
      </Testables>
   </TestAction>
   <LaunchAction
      selectedDebuggerIdentifier = "Xcode.DebuggerFoundation.Debugger.LLDB"
      selectedLauncherIdentifier = "Xcode.DebuggerFoundation.Launcher.LLDB"
      launchStyle = "0"
      useCustomWorkingDirectory = "NO"
      ignoresPersistentViewsOnFail = "NO"
      debugDocumentVersioning = "YES"
      debugServiceExtension = "internal"
      allowLocationSimulation = "YES">
      <BuildableProductRunnable
         runnableDebuggingMode = "0">
{ref_nested}
      </BuildableProductRunnable>
   </LaunchAction>
   <ProfileAction
      shouldUseLaunchSchemeArgsEnv = "YES"
      savedToolIdentifier = ""
      useCustomWorkingDirectory = "NO"
      debugDocumentVersioning = "YES">
      <BuildableProductRunnable
         runnableDebuggingMode = "0">
{ref_nested}
      </BuildableProductRunnable>
   </ProfileAction>
   <AnalyzeAction
      buildConfiguration = "Debug">
   </AnalyzeAction>
   <ArchiveAction
      buildConfiguration = "Release"
      revealArchiveInOrganizer = "YES">
   </ArchiveAction>
</Scheme>
'''

out = proj.parent / "xcshareddata/xcschemes/App.xcscheme"
out.parent.mkdir(parents=True, exist_ok=True)
out.write_text(scheme)
print(f"wrote {out} (target {tid})")
