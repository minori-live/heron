import prettier from "eslint-config-prettier"
import oxlintPlugin from "eslint-plugin-oxlint"
import vue from "eslint-plugin-vue"
import globals from "globals"
import tseslint from "typescript-eslint"

import oxlintConfig, { generatedAndBuildPaths } from "./oxlint.config.ts"

const vueFiles = ["docs/.vitepress/**/*.vue"]
const scopeToVue = <Config extends object>(configs: Config[]) =>
  configs.map((config) => ({ ...config, files: vueFiles }))

export default tseslint.config(
  {
    ignores: generatedAndBuildPaths
  },
  ...scopeToVue(tseslint.configs.recommendedTypeChecked),
  ...scopeToVue(vue.configs["flat/recommended"]),
  {
    files: vueFiles,
    languageOptions: {
      globals: globals.browser,
      parserOptions: {
        extraFileExtensions: [".vue"],
        parser: tseslint.parser,
        project: ["./docs/tsconfig.json"],
        tsconfigRootDir: import.meta.dirname
      }
    },
    rules: {
      "no-dupe-args": "error",
      "no-octal": "error",
      "no-undef": "error",
      "@typescript-eslint/no-unused-vars": [
        "error",
        {
          argsIgnorePattern: "^_",
          caughtErrorsIgnorePattern: "^_",
          varsIgnorePattern: "^_"
        }
      ],
      "@typescript-eslint/require-await": "off"
    }
  },
  ...oxlintPlugin.buildFromOxlintConfig(oxlintConfig, { typeAware: false }),
  prettier
)
