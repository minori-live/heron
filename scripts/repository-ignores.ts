/**
 * Paths no repository tool should read.
 *
 * `eslint.config.ts`, `oxlint.config.ts` and `oxfmt.config.ts` each carried a
 * hand-copied version of this list. They had already drifted — the formatter
 * list also names lock files and generated TOML — so the shared part and the
 * formatter-only additions are separated here rather than in three files.
 */

/**
 * Generated, vendored and build output directories and files.
 *
 * `.agents/skills/` is checked into git for fresh agent checkouts, but remains
 * formatter/linter-ignored because copies are regenerated from `apm.yml`.
 * `apm_modules/` is the local APM package cache and stays git-ignored.
 */
export const generatedAndBuildPaths = [
  ".agents/skills/",
  ".pnpm-store/",
  "apm_modules/",
  "**/.nsh/",
  "**/.vitepress/cache/",
  "**/node_modules/",
  "**/dist/",
  "**/out/",
  "**/release/",
  "**/test-results/",
  "**/playwright-report/",
  "**/target/",
  "**/third_party/",
  // Vendored Rubber Band sources; leave upstream formatting untouched.
  "crates/rubberband-sys/vendor/"
]

/**
 * What the formatter must leave byte-identical.
 *
 * Beyond the generated paths above, lock files and every TOML source are
 * maintained by their own tools and by hand.
 */
export const formatIgnorePatterns = [
  ...generatedAndBuildPaths,
  "**/*.toml",
  "Cargo.lock",
  "apm.lock.yaml",
  "mise.lock",
  "pnpm-lock.yaml"
]
