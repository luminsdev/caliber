import js from "@eslint/js";
import reactHooks from "eslint-plugin-react-hooks";
import reactRefresh from "eslint-plugin-react-refresh";
import tseslint from "typescript-eslint";

const MODULE_IDS = ["monitor", "power", "processes", "hygiene"];

const crossModuleBoundaryConfigs = MODULE_IDS.map((moduleId) => {
  const forbiddenSiblings = MODULE_IDS.filter((other) => other !== moduleId);
  const patterns = forbiddenSiblings.flatMap((sibling) => [
    `@/modules/${sibling}`,
    `@/modules/${sibling}/*`,
    `../${sibling}`,
    `../${sibling}/*`,
    `../../${sibling}`,
    `../../${sibling}/*`,
    `../../../${sibling}`,
    `../../../${sibling}/*`,
    `../../modules/${sibling}`,
    `../../modules/${sibling}/*`,
  ]);

  return {
    files: [`src/modules/${moduleId}/**/*.{ts,tsx}`],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          paths: [
            {
              name: "@tauri-apps/api/core",
              message:
                "Feature modules must use generated typed bindings from @/shared/ipc instead of raw Tauri invoke().",
            },
          ],
          patterns: [
            {
              group: patterns,
              message:
                "Cross-module imports are forbidden. Coordinate through core/event_bus or shared primitives.",
            },
          ],
        },
      ],
    },
  };
});

export default tseslint.config(
  {
    ignores: [
      "dist/**",
      "src-tauri/**",
      "coverage/**",
      "src/shared/ipc/bindings.ts",
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    files: ["public/**/*.js"],
    languageOptions: {
      globals: {
        window: "readonly",
        document: "readonly",
        URLSearchParams: "readonly",
      },
    },
  },
  {
    files: ["src/**/*.{ts,tsx}"],
    plugins: {
      "react-hooks": reactHooks,
      "react-refresh": reactRefresh,
    },
    rules: {
      ...reactHooks.configs.recommended.rules,
      "react-refresh/only-export-components": [
        "warn",
        { allowConstantExport: true },
      ],
      "@typescript-eslint/no-explicit-any": "error",
      "@typescript-eslint/no-unused-vars": [
        "error",
        { argsIgnorePattern: "^_", varsIgnorePattern: "^_" },
      ],
      "no-console": ["error", { allow: ["warn", "error"] }],
    },
  },
  {
    files: ["src/**/*.{ts,tsx}"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          paths: [
            {
              name: "@tauri-apps/api/core",
              message:
                "Use generated typed bindings from @/shared/ipc instead of raw Tauri invoke().",
            },
          ],
        },
      ],
    },
  },
  ...crossModuleBoundaryConfigs,
);
