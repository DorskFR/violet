<script lang="ts">
	import { Button, EmptyState } from '@dorsk/tsumikit';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { m } from '#lib/paraglide/messages.js';

	const notFound = $derived(page.status === 404);
	const title = $derived(
		notFound ? m.error_not_found_title() : m.error_server_title(),
	);
	const description = $derived(
		notFound
			? m.error_not_found_description()
			: m.error_server_description(),
	);
</script>

<svelte:head>
	<title>{m.error_page_title({ title })}</title>
</svelte:head>

<EmptyState tone="danger" icon="alert-circle" {title} {description}>
	{#snippet action()}
		{#if notFound}
			<Button variant="primary" href={resolve('/')}>{m.error_go_to_search()}</Button>
		{:else}
			<Button variant="primary" onclick={() => location.reload()}>{m.error_try_again()}</Button>
			<Button href={resolve('/')}>{m.error_go_to_search()}</Button>
		{/if}
	{/snippet}
</EmptyState>
