<script lang="ts">
	import { passkeyError } from '@dorsk/kagi';
	import { Button, Card, Heading, Stack, Text } from '@dorsk/tsumikit';
	import { onMount } from 'svelte';
	import { replaceState } from '$app/navigation';
	import { api } from '#lib/api';
	import { signInError } from '#lib/auth';
	import { m } from '#lib/paraglide/messages.js';
	import { signInWithPasskey } from '#lib/passkeys';
	import { signedInAs } from '#lib/session.svelte.ts';

	// Named, so that the browser hands the code to this app and to no other that claims the address.
	const APP = 'dev.dorsk.violet';
	const challenge = location.hash.slice(1);
	let address = $state('');
	let failure = $state('');
	let busy = $state(false);

	onMount(() => {
		if (location.hash) replaceState(location.pathname, {});
	});

	async function letIn() {
		busy = true;
		failure = '';
		try {
			signedInAs(await signInWithPasskey());
			const { code } = await api.appStart(challenge);
			address = `intent://signed-in?code=${encodeURIComponent(code)}#Intent;scheme=${APP};package=${APP};end`;
			location.href = address;
			setTimeout(() => (address = ''), 60_000);
		} catch (e) {
			failure =
				e instanceof DOMException
					? passkeyError(e, m.login_failed())
					: signInError(e, m.login_failed());
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head>
	<title>{m.app_title()}</title>
</svelte:head>

<div class="page gate">
	<Card padding="lg">
		<Stack gap="var(--sp-4)">
			<Heading level={1} size="lg">{m.app_title()}</Heading>
			{#if !challenge}
				<Text as="p">{m.app_nobody_asked()}</Text>
			{:else if address}
				<Button as="a" href={address} variant="primary" block>{m.app_back()}</Button>
			{:else}
				<Text as="p">{m.app_wants_in()}</Text>
				<Button variant="primary" block loading={busy} onclick={letIn}>{m.app_let_in()}</Button>
			{/if}
			{#if failure}
				<Text as="p" tone="danger" size="sm" role="alert">{failure}</Text>
			{/if}
		</Stack>
	</Card>
</div>

<style>
	.gate {
		max-inline-size: 26rem;
		margin-inline: auto;
		padding-block-start: var(--sp-10);
	}
</style>
