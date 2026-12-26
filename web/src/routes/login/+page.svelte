<script lang="ts">
	import {
		Button,
		Callout,
		Card,
		EmptyState,
		Field,
		Heading,
		Input,
		Skeleton,
		Stack,
		Text,
	} from '@dorsk/tsumikit';
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { type AuthState, api, errorMessage, type Me } from '#lib/api';
	import { hasSession, safeNext, signInError } from '#lib/auth';
	import { offerAutofill, signInWithPasskey, signUp } from '#lib/passkeys';
	import { m } from '#lib/paraglide/messages.js';
	import { loginIs, signedInAs } from '#lib/session.svelte.ts';
	import { passkeyError, passkeysSupported } from '@dorsk/kagi';

	const uid = $props.id();

	let auth = $state<AuthState | null>(null);
	let loadError = $state('');
	let name = $state('');
	let token = $state('');
	let password = $state('');
	let withPassword = $state(!!window.genkan);
	let busy = $state(false);
	let failure = $state('');
	let round = $state(0);

	const next = $derived(safeNext(page.url.searchParams.get('next')));
	/** The app has no passkeys of its own: the browser lends it a sign-in. */
	const app = window.genkan;
	const canPasskey = !app && passkeysSupported();

	async function load() {
		loadError = '';
		try {
			auth = await api.auth();
			loginIs(auth);
			if (auth.user) signedInAs(auth.user);
		} catch (e) {
			loadError = errorMessage(e, m.login_load_failed());
		}
	}

	load();

	async function signedIn(me: Me) {
		signedInAs(me);
		if (auth) loginIs({ mode: auth.mode, setup: false });
		await goto(next);
	}

	function explain(e: unknown, fallback: string): string {
		return e instanceof DOMException ? passkeyError(e, fallback) : signInError(e, fallback);
	}

	$effect(() => {
		if (!auth || auth.mode === 'off' || auth.setup || hasSession(auth.user) || !canPasskey) return;
		void round;
		return offerAutofill(signedIn, (e) => (failure = explain(e, m.login_failed())));
	});

	async function fromBrowser() {
		const answer = await app?.takeSignIn();
		if (answer) await attempt(() => api.appFinish(answer), m.login_failed());
	}

	async function askBrowser() {
		failure = '';
		await app?.signIn().catch(() => {
			failure = m.login_no_browser();
		});
	}

	onMount(() => {
		if (!app) return;
		app.onSignedIn(fromBrowser);
		void fromBrowser();
	});

	async function attempt(run: () => Promise<Me>, fallback: string) {
		busy = true;
		failure = '';
		try {
			await signedIn(await run());
		} catch (e) {
			failure = explain(e, fallback);
			password = '';
			round += 1;
		} finally {
			busy = false;
		}
	}

	function create(event: SubmitEvent) {
		event.preventDefault();
		const who = name.trim();
		if (!who) {
			failure = m.login_name_missing();
			return;
		}
		if (!token.trim()) {
			failure = m.login_token_missing();
			return;
		}
		attempt(() => signUp(who, token.trim()), m.login_create_failed());
	}

	function signIn(event: SubmitEvent) {
		event.preventDefault();
		const who = name.trim();
		if (!withPassword) {
			attempt(() => signInWithPasskey(who || undefined), m.login_failed());
			return;
		}
		if (!who || !password) {
			failure = m.login_credentials_missing();
			return;
		}
		attempt(() => api.login(who, password), m.login_failed());
	}
</script>

<svelte:head>
	<title>{auth?.setup ? m.login_page_title_setup() : m.login_page_title()}</title>
</svelte:head>

<div class="page login">
	{#if loadError}
		<EmptyState
			tone="danger"
			icon="alert-circle"
			title={m.login_load_error_title()}
			description={loadError}
			actionLabel={m.login_try_again()}
			onAction={load}
		/>
	{:else if !auth}
		<Skeleton lines={6} />
	{:else if auth.mode === 'off'}
		<Callout tone="info" title={m.login_off_title()}>
			{m.login_off_body()}
		</Callout>
		<div>
			<Button variant="primary" onclick={() => goto(next)}>{m.login_continue()}</Button>
		</div>
	{:else if hasSession(auth.user) && auth.user}
		<Callout tone="ok" title={m.login_signed_in_title()}>
			{m.login_signed_in_as({ name: auth.user.name ?? '' })}
		</Callout>
		<div>
			<Button variant="primary" onclick={() => goto(next)}>{m.login_continue()}</Button>
		</div>
	{:else if auth.setup}
		<Card padding="lg">
			<form class="form" onsubmit={create} novalidate>
				<Stack gap="var(--sp-3)">
					<Heading level={1} size="lg">{m.login_setup_heading()}</Heading>
					<Text as="p" tone="muted" size="sm">
						{m.login_setup_intro()}
					</Text>
					<Field label={m.login_name()} for="{uid}-name">
						<Input
							id="{uid}-name"
							bind:value={name}
							autocomplete="username"
							autocapitalize="none"
							spellcheck={false}
							required
						/>
					</Field>
					<Field
						label={m.login_setup_token()}
						for="{uid}-token"
						hint={m.login_setup_token_hint()}
					>
						<Input
							id="{uid}-token"
							bind:value={token}
							autocomplete="off"
							autocapitalize="none"
							spellcheck={false}
							required
						/>
					</Field>
					{#if failure}
						<Text as="p" tone="danger" size="sm" role="alert">{failure}</Text>
					{/if}
					{#if canPasskey}
						<Button type="submit" variant="primary" block loading={busy}>
							{m.login_create_with_passkey()}
						</Button>
					{:else}
						<Callout tone="warn" title={m.login_no_passkeys_title()}>
							{m.login_no_passkeys_body()}
						</Callout>
					{/if}
				</Stack>
			</form>
		</Card>
	{:else}
		<Card padding="lg">
			<form class="form" onsubmit={signIn} novalidate>
				<Stack gap="var(--sp-3)">
					<Heading level={1} size="lg">{m.login_heading()}</Heading>
					<Field
						label={m.login_name()}
						for="{uid}-name"
						hint={withPassword ? undefined : m.login_name_hint()}
					>
						<Input
							id="{uid}-name"
							bind:value={name}
							autocomplete="username webauthn"
							autocapitalize="none"
							spellcheck={false}
						/>
					</Field>
					{#if withPassword}
						<Field label={m.login_password()} for="{uid}-password">
							<Input
								id="{uid}-password"
								type="password"
								bind:value={password}
								autocomplete="current-password"
							/>
						</Field>
					{/if}
					{#if failure}
						<Text as="p" tone="danger" size="sm" role="alert">{failure}</Text>
					{/if}
					{#if app}
						<Button type="submit" block disabled={busy}>{m.login_with_password()}</Button>
						<Button variant="primary" block loading={busy} onclick={askBrowser}>
							{m.login_with_passkey()}
						</Button>
						<Text as="p" tone="muted" size="sm">{m.login_app_hint()}</Text>
					{:else if withPassword || !canPasskey}
						<Button type="submit" variant="primary" block loading={busy}>
							{m.login_with_password()}
						</Button>
					{:else}
						<Button type="submit" variant="primary" block loading={busy}>
							{m.login_with_passkey()}
						</Button>
					{/if}
					{#if canPasskey}
						<Button
							variant="ghost"
							size="sm"
							disabled={busy}
							onclick={() => {
								withPassword = !withPassword;
								failure = '';
							}}
						>
							{withPassword ? m.login_use_passkey() : m.login_use_password()}
						</Button>
					{/if}
				</Stack>
			</form>
		</Card>
	{/if}
</div>

<style>
	.login {
		max-inline-size: 26rem;
		margin-inline: auto;
		padding-block-start: var(--sp-10);
	}
	.form {
		display: contents;
	}
</style>
