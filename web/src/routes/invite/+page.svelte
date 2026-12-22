<script lang="ts">
	import {
		Button,
		Callout,
		Card,
		EmptyState,
		Heading,
		Skeleton,
		Stack,
		Text,
	} from '@dorsk/tsumikit';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { api, errorMessage, type Invited } from '#lib/api';
	import { signInError } from '#lib/auth';
	import { acceptInvite } from '#lib/passkeys';
	import { m } from '#lib/paraglide/messages.js';
	import { signedInAs } from '#lib/session.svelte.ts';
	import { passkeyError, passkeysSupported } from '@dorsk/kagi';

	const token = $derived(page.url.hash.slice(1));
	const canPasskey = passkeysSupported();

	let invited = $state<Invited | null>(null);
	let gone = $state('');
	let busy = $state(false);
	let failure = $state('');

	$effect(() => {
		invited = null;
		gone = '';
		api.invite(token).then(
			(found) => (invited = found),
			(e) => (gone = errorMessage(e, m.invite_load_failed())),
		);
	});

	async function accept() {
		busy = true;
		failure = '';
		try {
			signedInAs(await acceptInvite(token));
			await goto(resolve('/'), { replaceState: true });
		} catch (e) {
			failure =
				e instanceof DOMException
					? passkeyError(e, m.invite_failed())
					: signInError(e, m.invite_failed());
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head>
	<title>{m.invite_page_title()}</title>
</svelte:head>

<div class="page invite">
	{#if gone}
		<EmptyState tone="danger" icon="alert-circle" title={m.invite_gone_title()} description={gone} />
	{:else if !invited}
		<Skeleton lines={5} />
	{:else}
		<Card padding="lg">
			<Stack gap="var(--sp-3)">
				<Heading level={1} size="lg">{m.invite_heading({ name: invited.name })}</Heading>
				<Text as="p" tone="muted" size="sm">{m.invite_intro()}</Text>
				{#if failure}
					<Text as="p" tone="danger" size="sm" role="alert">{failure}</Text>
				{/if}
				{#if canPasskey}
					<Button variant="primary" block loading={busy} onclick={accept}>
						{m.login_create_with_passkey()}
					</Button>
				{:else}
					<Callout tone="warn" title={m.login_no_passkeys_title()}>
						{m.login_no_passkeys_body()}
					</Callout>
				{/if}
			</Stack>
		</Card>
	{/if}
</div>

<style>
	.invite {
		max-inline-size: 26rem;
		margin-inline: auto;
		padding-block-start: var(--sp-10);
	}
</style>
