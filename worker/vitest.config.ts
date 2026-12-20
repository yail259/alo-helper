import { cloudflareTest, readD1Migrations } from "@cloudflare/vitest-plugin";
import { defineConfig } from "vitest/config";

export default defineConfig(async () => {
	const migrations = await readD1Migrations("./migrations");
	return {
		plugins: [
			cloudflareTest({
				wrangler: { configPath: "./wrangler.jsonc" },
				miniflare: {
					bindings: {
						TEST_MIGRATIONS: migrations,
						ANTHROPIC_API_KEY: "sk-real-key",
						PUBLIC_URL: "https://alo.example",
						SECRET_KEY: "test-secret-key",
						SIGNUP_EMAILS: "sam@example.com,eve@example.com",
						ADMIN_EMAILS: "Sam@Example.com",
						VAPID_PUBLIC_KEY: "test",
						VAPID_PRIVATE_KEY: "test",
						UPSTREAM_URL: "https://upstream.test/v1/messages",
						UPLOAD_TOKEN: "test-upload-token",
						OPENROUTER_API_KEY: "sk-or-test",
						DECIDE_URL: "https://upstream.test/decide",
					},
				},
			}),
		],
		test: { setupFiles: ["./test/setup.ts"] },
	};
});
