# xcbuild documentation site

Docusaurus site for the xcbuild documentation. Content in `docs/` is
generated from the repository's Markdown (`README.md`, `docs/`,
`patches/README.md`, `CONTRIBUTING.md`); edit those files and re-run:

```sh
uv run python site/scripts/gen-docs.py
```

or edit `site/docs/` directly for site-only pages.

## Local development

```sh
bun install
bun start            # dev server at http://localhost:3000
bun run build        # static build in build/ (English) and build/vi/
bun run serve        # serve the static build
bun run typecheck
```

## Languages

English is the default locale and Vietnamese (`vi`) is the second one;
the locale dropdown in the navbar switches between them. UI strings live
in `i18n/vi/docusaurus-theme-classic/` and the translated pages in
`i18n/vi/docusaurus-plugin-content-docs/current/` (a page without a
translation falls back to English). Regenerate the theme translation
skeletons after changing navbar/footer labels:

```sh
bun run write-translations -- --locale vi
```

The theme colours (indigo palette, dark mode) are in `src/css/custom.css`.

## Hosting

One site, three URLs, two deployments:

| URL | Host | `DOCS_URL` / `DOCS_BASE_URL` |
|---|---|---|
| https://thinhphoenix.github.io/xcbuild/ | GitHub Pages (project site) | `https://thinhphoenix.github.io` / `/xcbuild/` |
| https://xcbuild.chila.io.vn/ | Cloudflare Pages (`xcbuild-docs`) | `https://xcbuild.chila.io.vn` / `/` |
| https://xcbuild.thinhphoenix.runs-on.dev/ | runs-on.dev subdomain → `xcbuild-docs.pages.dev` | same as Cloudflare |

`.github/workflows/docs.yml` builds both variants and deploys them on
every push to `master` that touches `site/`. It needs the repository
secrets `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`, and GitHub
Pages must be set to "GitHub Actions" as its source.

Build for another host by hand:

```sh
DOCS_URL=https://example.com DOCS_BASE_URL=/ bun run build
```

On Windows Git Bash, prefix with `MSYS_NO_PATHCONV=1`: MSYS rewrites a lone
`/` in `DOCS_BASE_URL=/` to its own install path (`/C:/Users/.../git/...`),
which breaks the site's asset URLs.
