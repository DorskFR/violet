<script lang="ts">
	import '../app.css';
	import {
		AppShell,
		Button,
		Callout,
		Icon,
		Link,
		Menu,
		Modal,
		NavBar,
		ThemePicker,
		Toaster,
		theme,
		toasts,
	} from '@dorsk/tsumikit';
	import { Hmm } from '@dorsk/hmm';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { api, errorMessage, onUnauthorized } from '#lib/api';
	import { hasSession, isEntry, loginHref, mustSetUp, needsPasskey, signInEntry } from '#lib/auth';
	import { loadMeta, meta, UI_VERSION } from '#lib/meta.svelte.ts';
	import { m } from '#lib/paraglide/messages.js';
	import { addPasskey } from '#lib/passkeys';
	import { loadLogin, session, signedInAs } from '#lib/session.svelte.ts';
	import { passkeyError, passkeysSupported } from '@dorsk/kagi';
	import { type Paper, throwAway } from '#lib/papers';
	import { papers } from '#lib/papers-db';
	import { canWrite } from '#lib/users';

	let { children } = $props();

	// Not in a private window or over plain http: sharing needs it, nothing else does.
	navigator.serviceWorker
		?.register('/share-worker.js', { updateViaCache: 'none' })
		.catch(() => {});

	if (!localStorage.getItem('tsumikit-theme')) {
		theme.hydrate({ mode: 'auto', light: 'light', dark: 'dark' });
	}

	onUnauthorized(() => {
		signedInAs(null);
		if (!isEntry(location.pathname)) goto(loginHref(location.pathname + location.search));
	});

	if (!isEntry(location.pathname)) api.me().then(signedInAs, () => {});
	loadLogin();
	loadMeta();

	let signingOut = $state(false);
	let adding = $state(false);
	let later = $state(sessionStorage.getItem('violet-passkey-later') === '1');

	async function addHere() {
		adding = true;
		try {
			const passkey = await addPasskey();
			signedInAs(await api.me());
			toasts.ok(m.layout_passkey_added({ name: passkey.name }));
		} catch (e) {
			toasts.error(passkeyError(e, m.layout_passkey_add_failed()));
		} finally {
			adding = false;
		}
	}

	function notNow() {
		sessionStorage.setItem('violet-passkey-later', '1');
		later = true;
	}

	let unfiled = $state.raw<Paper[]>([]);
	let asking = $state(false);

	async function leave() {
		unfiled = await papers.of(session.me?.name ?? '').catch(() => []);
		if (unfiled.length > 0) asking = true;
		else await signOut();
	}

	async function throwAndLeave() {
		signingOut = true;
		try {
			for (const paper of unfiled) {
				if ((await throwAway(api, papers, paper)).state === 'doubt') {
					toasts.error(m.layout_unfiled_doubt());
					return;
				}
			}
		} catch (e) {
			toasts.error(errorMessage(e, m.layout_sign_out_failed()));
			return;
		} finally {
			signingOut = false;
			asking = false;
		}
		await signOut();
	}

	async function signOut() {
		signingOut = true;
		try {
			await api.logout();
			signedInAs(null);
			await goto(resolve('/login'));
		} catch (e) {
			toasts.error(errorMessage(e, m.layout_sign_out_failed()));
		} finally {
			signingOut = false;
		}
	}

	const me = $derived(session.me);
	const path = $derived(page.url.pathname);
	const onLogin = $derived(isEntry(path));

	$effect(() => {
		if (mustSetUp(session.login, path)) goto(resolve('/login'));
	});

	const offerPasskey = $derived(
		needsPasskey(me) && !window.genkan && passkeysSupported() && !later && !path.startsWith('/account'),
	);
	const entry = $derived(onLogin ? null : signInEntry(session.login, me));
	let linksElsewhere = $state(false);
	async function checkLinks() {
		const links = await window.genkan?.links().catch(() => null);
		linksElsewhere = links?.known === true && !links.here;
	}

	$effect(() => {
		if (!window.genkan) return;
		void checkLinks();
		document.addEventListener('visibilitychange', checkLinks);
		return () => document.removeEventListener('visibilitychange', checkLinks);
	});

	// The app colours the phone's status bar by it.
	$effect(() => {
		theme.resolved;
		const colour = getComputedStyle(document.body).backgroundColor;
		document.querySelector('meta[name="theme-color"]')?.setAttribute('content', colour);
	});

	const base = $derived([
		{
			href: resolve('/'),
			label: m.layout_nav_search(),
			icon: 'search' as const,
			current: path === '/' || path.startsWith('/documents'),
		},
		{
			href: resolve('/activity'),
			label: m.layout_nav_activity(),
			icon: 'clock' as const,
			current: path.startsWith('/activity'),
		},
		{
			href: resolve('/status'),
			label: m.layout_nav_inbox(),
			icon: 'upload' as const,
			current: path.startsWith('/status'),
		},
	]);
	const items = $derived(
		canWrite(me)
			? [
					...base,
					{
						href: resolve('/scan'),
						label: m.layout_nav_scan(),
						icon: 'image' as const,
						current: path.startsWith('/scan'),
					},
					{
						href: resolve('/settings'),
						label: m.layout_nav_settings(),
						icon: 'settings' as const,
						current: path.startsWith('/settings'),
					},
				]
			: base,
	);
	const versions = $derived(m.layout_versions({ ui: UI_VERSION, server: meta.server || '?' }));
	const userItems = $derived([
		...(entry
			? [
					{
						id: 'sign-in',
						label: entry,
						icon: 'key-round' as const,
						onselect: () => goto(loginHref(page.url.pathname + page.url.search)),
					},
				]
			: []),
		...(hasSession(me)
			? [
					{
						id: 'account',
						label: m.layout_account(),
						icon: 'user' as const,
						onselect: () => goto(resolve('/account')),
					},
				]
			: []),
		...(linksElsewhere
			? [
					{
						id: 'links',
						label: m.layout_open_links_here(),
						icon: 'link' as const,
						onselect: () => void window.genkan?.chooseLinks(),
					},
				]
			: []),
		{ id: 'versions', label: versions, icon: 'info' as const, disabled: true },
		...(hasSession(me)
			? [
					{
						id: 'sign-out',
						label: m.layout_sign_out(),
						icon: 'log-out' as const,
						onselect: leave,
					},
				]
			: []),
	]);
	const feedbackContext = () => ({
		app: 'violet',
		appVersion: UI_VERSION,
		serverVersion: meta.server,
		route: page.route.id,
	});
</script>

<svelte:head>
	<title>violet</title>
</svelte:head>

<AppShell sidebarWidth="0px">
	{#snippet header()}
		<div class="bar">
			<Link href={resolve('/')} tone="inherit" underline="none" class="brand">
				<span class="brand-mark">
					<img class="logo" src="/favicon.svg" alt="" width="24" height="24" /><span
						class="wordmark">violet</span
					>
				</span>
			</Link>
			{#if !onLogin}
				<div class="nav">
					<NavBar {items} label={m.layout_nav_main()} orientation="inline" labels="full" />
				</div>
			{/if}
			<div class="end">
				<ThemePicker auto variant="ghost" placement="bottom-end" />
				{#if entry}
					<span class="wide">
						<Button size="sm" href={loginHref(page.url.pathname + page.url.search)}>
							{entry}
						</Button>
					</span>
				{/if}
				<Menu
					label={me?.name ? m.layout_account_of({ name: me.name }) : m.layout_menu()}
					items={userItems}
					placement="bottom-end"
					variant={needsPasskey(me) ? 'primary' : 'ghost'}
					disabled={signingOut}
				>
					{#snippet trigger()}
						{#if me?.name}<span class="who">{me.name}</span>{/if}
						<span class={me?.name ? 'who-icon' : ''}><Icon name="user" /></span>
					{/snippet}
				</Menu>
			</div>
		</div>
	{/snippet}
	<div class="content">
		{#if offerPasskey}
			<div class="offer">
				<Callout tone="info" icon="key-round" title={m.layout_offer_title()}>
					{m.layout_offer_body()}
					{#snippet actions()}
						<Button size="sm" variant="primary" loading={adding} onclick={addHere}>
							{m.layout_offer_add()}
						</Button>
						<Button size="sm" variant="ghost" disabled={adding} onclick={notNow}>{m.layout_offer_later()}</Button>
					{/snippet}
				</Callout>
			</div>
		{/if}
		{@render children()}
	</div>
</AppShell>
{#if asking}
	<Modal
		title={m.layout_unfiled_title({ count: unfiled.length })}
		tone="warn"
		busy={signingOut}
		onclose={() => (asking = false)}
	>
		{#snippet body()}{m.layout_unfiled_body()}{/snippet}
		{#snippet footer()}
			<Button variant="danger" disabled={signingOut} onclick={throwAndLeave}>
				{m.layout_unfiled_throw()}
			</Button>
			<Button
				variant="primary"
				disabled={signingOut}
				onclick={() => {
					asking = false;
					goto(resolve('/add'));
				}}
			>
				{m.layout_unfiled_file()}
			</Button>
		{/snippet}
	</Modal>
{/if}
<Toaster />
<Hmm projectKey="violet" endpoint={meta.feedbackUrl} context={feedbackContext} />

<style>
	.bar {
		--nav-h: var(--touch-target);
		display: flex;
		align-items: center;
		gap: var(--sp-3);
		inline-size: 100%;
		max-inline-size: 84rem;
		margin-inline: auto;
	}
	.bar :global(.brand) {
		flex-shrink: 0;
		font-weight: 650;
		font-size: var(--fs-lg);
		letter-spacing: 0.01em;
	}
	.brand-mark {
		display: inline-flex;
		align-items: center;
		gap: var(--sp-2);
		white-space: nowrap;
	}
	.logo {
		display: block;
		inline-size: 1.5rem;
		block-size: 1.5rem;
	}
	.nav {
		min-inline-size: 0;
	}
	.who {
		max-inline-size: 10rem;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.who-icon {
		display: none;
	}
	.end {
		display: flex;
		align-items: center;
		gap: var(--sp-2);
		margin-inline-start: auto;
	}
	.wide {
		display: flex;
		align-items: center;
		gap: var(--sp-2);
	}
	@media (max-width: 48rem) {
		.wide,
		.who {
			display: none;
		}
		.who-icon {
			display: inline-flex;
		}
		.bar :global(.navbar-link) {
			min-inline-size: var(--touch-target);
		}
		.bar :global(.navbar-label) {
			position: absolute;
			inset-block-start: 0;
			inset-inline-start: 0;
			inline-size: 1px;
			block-size: 1px;
			overflow: hidden;
			clip-path: inset(50%);
			white-space: nowrap;
		}
	}
	@media (max-width: 39.99rem) {
		.bar {
			gap: var(--sp-1);
		}
		.wordmark {
			position: absolute;
			inline-size: 1px;
			block-size: 1px;
			overflow: hidden;
			clip-path: inset(50%);
			white-space: nowrap;
		}
	}
	.offer {
		padding-block-start: var(--sp-3);
	}
	.content {
		box-sizing: border-box;
		padding-inline: var(--sp-4);
		inline-size: 100%;
		max-inline-size: 84rem;
		margin-inline: auto;
	}
</style>
