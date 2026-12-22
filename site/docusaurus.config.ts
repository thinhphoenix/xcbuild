import {themes as prismThemes} from 'prism-react-renderer';
import type {Config} from '@docusaurus/types';
import type * as Preset from '@docusaurus/preset-classic';

// This runs in Node.js - Don't use client-side code here (browser APIs, JSX...)

/*
 * One site, several hosts: GitHub Pages serves the project site under
 * /xcbuild/, while the custom domains (Cloudflare Pages) serve the root.
 * The deploy workflow builds once per host with these variables set.
 */
const siteUrl = process.env.DOCS_URL ?? 'https://thinhphoenix.github.io';
const siteBaseUrl = process.env.DOCS_BASE_URL ?? '/xcbuild/';

const config: Config = {
  title: 'xcbuild',
  tagline: 'Build iOS apps without a Mac on Windows, Linux and WSL',
  favicon: 'img/favicon.png',

  // Future flags, see https://docusaurus.io/docs/api/docusaurus-config#future
  future: {
    v4: true, // Improve compatibility with the upcoming Docusaurus v4
  },

  // The production URL and the path the site is served under.
  url: siteUrl,
  baseUrl: siteBaseUrl,

  // GitHub pages deployment config.
  organizationName: 'thinhphoenix',
  projectName: 'xcbuild',

  onBrokenLinks: 'warn',
  onBrokenAnchors: 'warn',

  // Google Search Console ownership verification (same token as the
  // domain's DNS TXT record).
  headTags: [
    {
      tagName: 'meta',
      attributes: {name: 'google-site-verification', content: 'TnHMzAmCXoRIxf1ao4PuvLYNjO6xYEcXM7qHwc3DFMs'},
    },
  ],

  // The pages are plain CommonMark copied from the repository: parse `.md`
  // as CommonMark (MDX only for `.mdx`), so autolinks like
  // <https://example.com> and inline HTML are not treated as JSX.
  markdown: {
    format: 'detect',
    hooks: {
      onBrokenMarkdownLinks: 'warn',
      onBrokenMarkdownImages: 'warn',
    },
  },

  // Even if you don't use internationalization, you can use this field to set
  // useful metadata like html lang.
  i18n: {
    defaultLocale: 'en',
    locales: ['en', 'vi'],
    localeConfigs: {
      en: {label: 'English', htmlLang: 'en'},
      vi: {label: 'Tiếng Việt', htmlLang: 'vi'},
    },
  },

  presets: [
    [
      'classic',
      {
        docs: {
          sidebarPath: './sidebars.ts',
          editUrl: 'https://github.com/thinhphoenix/xcbuild/tree/master/site/docs/',
        },
        blog: false,
        theme: {
          customCss: './src/css/custom.css',
        },
      } satisfies Preset.Options,
    ],
  ],

  themeConfig: {
    image: 'img/xcbuild-social.png',
    colorMode: {
      respectPrefersColorScheme: true,
    },
    navbar: {
      title: 'xcbuild',
      logo: {
        alt: 'xcbuild',
        src: 'img/xcbuild-icon.png',
      },
      items: [
        {
          type: 'docSidebar',
          sidebarId: 'docs',
          position: 'left',
          label: 'Docs',
        },
        {
          href: 'https://github.com/thinhphoenix/xcbuild',
          label: 'GitHub',
          position: 'right',
        },
        {
          type: 'localeDropdown',
          position: 'right',
        },
      ],
    },
    footer: {
      style: 'dark',
      links: [
        {
          title: 'Docs',
          items: [
            {
              label: 'Overview',
              to: '/docs/',
            },
            {
              label: 'WSL setup',
              to: '/docs/wsl-setup',
            },
            {
              label: 'Maintenance',
              to: '/docs/maintenance',
            },
          ],
        },
        {
          title: 'Project',
          items: [
            {
              label: 'GitHub',
              href: 'https://github.com/thinhphoenix/xcbuild',
            },
            {
              label: 'Issues',
              href: 'https://github.com/thinhphoenix/xcbuild/issues',
            },
          ],
        },
        {
          title: 'Hosts',
          items: [
            {
              label: 'xcbuild.chila.io.vn',
              href: 'https://xcbuild.chila.io.vn/',
            },
            {
              label: 'xcbuild.thinhphoenix.runs-on.dev',
              href: 'https://xcbuild.thinhphoenix.runs-on.dev/',
            },
          ],
        },
      ],
      copyright: `Copyright © ${new Date().getFullYear()} xcbuild contributors.`,
    },
    prism: {
      theme: prismThemes.github,
      darkTheme: prismThemes.dracula,
    },
  } satisfies Preset.ThemeConfig,
};

export default config;
