import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    // A fixed zone, with a daylight saving change in late October, for the date tests.
    env: { TZ: "Europe/Zurich" },
    // In English, whatever this computer is set to (src/test-setup.ts).
    setupFiles: ["src/test-setup.ts"],
    // Longer than a wait in a test (src/test-setup.ts), so that one says what it waited for.
    testTimeout: 20_000,
  },
});
