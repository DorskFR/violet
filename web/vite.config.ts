import { readFileSync } from 'node:fs';
import { paraglideVitePlugin } from '@inlang/paraglide-js';
import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vitest/config';
import { mockBackend } from './mock/plugin.ts';

const backend = process.env.VIOLET_BACKEND ?? 'http://localhost:8080';
const mock = process.env.VIOLET_MOCK === '1';
const { version } = JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf8'));

export default defineConfig({
	define: { __UI_VERSION__: JSON.stringify(version) },
	plugins: [
		...(mock ? [mockBackend()] : []),
		paraglideVitePlugin({
			project: './project.inlang',
			outdir: './src/lib/paraglide',
			strategy: ['baseLocale'],
		}),
		sveltekit({
			preprocess: vitePreprocess(),
			adapter: adapter({ pages: 'build', assets: 'build', fallback: 'index.html', strict: false }),
		}),
	],
	server: {
		proxy: mock
			? undefined
			: Object.fromEntries(
					['/api', '/version', '/ui-config'].map((path) => [path, { target: backend }]),
				),
	},
	test: {
		include: ['src/**/*.test.ts', 'mock/**/*.test.ts'],
		environment: 'node',
	},
});
