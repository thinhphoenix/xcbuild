#!/usr/bin/env python3
"""Generate the Docusaurus docs pages from the repository's Markdown.

Usage (from anywhere): uv run python site/scripts/gen-docs.py

The site's docs are plain CommonMark copies of the repository docs, with
relative links rewritten to absolute GitHub URLs so they work on the site.
Edit the source files (README.md, docs/, patches/README.md, CONTRIBUTING.md)
and re-run this script, or edit site/docs/ directly for site-only pages.
"""
import re
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
OUT = REPO / 'site' / 'docs'

REPO_URL = 'https://github.com/thinhphoenix/xcbuild'
BLOB = REPO_URL + '/blob/master/'
RAW = 'https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/'


def rewrite_links(text: str) -> str:
    def repl(m: re.Match) -> str:
        target = m.group(1)
        if re.match(r'^(https?:|mailto:|#)', target):
            return m.group(0)
        anchor = ''
        if '#' in target:
            target, anchor = target.split('#', 1)
            anchor = '#' + anchor
        target = target.strip()
        if target.startswith('assets/'):
            return f']({RAW}{target}{anchor})'
        return f']({BLOB}{target.lstrip("./")}{anchor})'

    return re.sub(r'\]\(([^)\s]+)\)', repl, text)


def convert(src: Path, dst_name: str, title: str, description: str = '') -> None:
    text = src.read_text(encoding='utf-8')
    # Drop the centered icon HTML of the README (before the title).
    text = re.sub(r'\A<p align="center">.*?</p>\s*', '', text, flags=re.S)
    # The front matter provides the title; drop the leading Markdown heading.
    text = re.sub(r'\A#\s+[^\n]*\n', '', text, count=1)
    text = rewrite_links(text)
    front = f'---\ntitle: {title}\n'
    if description:
        escaped = description.replace('\\', '\\\\').replace('"', '\\"')
        front += f'description: "{escaped}"\n'
    front += '---\n\n'
    (OUT / dst_name).write_text(front + text.lstrip('\n'), encoding='utf-8')
    print('wrote', dst_name)


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    convert(
        REPO / 'README.md', 'index.md', 'Overview',
        'Build iOS apps on Linux and WSL without a Mac with xcbuild: an Xcode-compatible '
        'build system for .xcodeproj/.xcworkspace projects (ObjC, Swift, Capacitor, '
        'React Native, Flutter).',
    )
    convert(
        REPO / 'docs' / 'WSL-SETUP.md', 'wsl-setup.md', 'WSL setup',
        'Set up xcbuild from scratch on WSL2 (Arch Linux): system packages, Apple SDK '
        'extraction, Swift toolchain, shim DEVELOPER_DIR and the acceptance matrix.',
    )
    convert(
        REPO / 'docs' / 'MAINTENANCE.md', 'maintenance.md', 'Limitations and maintenance',
        'Known limitations of building iOS apps on Linux without a Mac, pinned Xcode/Swift '
        'versions, the Ninja executor and ccache, incremental builds, patches and upgrade steps.',
    )
    convert(
        REPO / 'patches' / 'README.md', 'patches.md', 'Third-party patches',
        'Minimal compatibility patches for third-party pods that the Linux Swift toolchain '
        'cannot compile unmodified, applied automatically by xcbuild at build time.',
    )
    convert(
        REPO / 'CONTRIBUTING.md', 'contributing.md', 'Contributing',
        'How to build and test xcbuild (CMake/Ninja C++ core, Rust shim) and the library '
        'overview for contributors.',
    )


if __name__ == '__main__':
    main()
