<script lang="ts">
	import { EmptyState, Heading, Skeleton, Text, toasts } from '@dorsk/tsumikit';
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import PaperCard from '#lib/components/PaperCard.svelte';
	import PhotoButton from '#lib/components/PhotoButton.svelte';
	import { newPage, newPaper, type Paper, readable } from '#lib/papers';
	import { papers } from '#lib/papers-db';
	import { m } from '#lib/paraglide/messages.js';
	import { session } from '#lib/session.svelte.ts';
	import { canWrite } from '#lib/users';

	const REFUSED: Record<string, () => string> = {
		type: m.add_refused_type,
		size: m.add_refused_size,
		full: m.add_refused_full,
		broken: m.add_refused_broken,
	};

	let waiting = $state.raw<Paper[] | null>(null);
	let loadedFor: string | null = null;
	const writer = $derived(canWrite(session.me));
	const owner = $derived(session.me?.name ?? '');

	async function load(share: string | null, refused: string | null) {
		if (loadedFor !== owner) waiting = null;
		loadedFor = owner;
		if (refused) toasts.error((REFUSED[refused] ?? m.add_refused_broken)());
		try {
			if (share && !(await papers.take(share, owner))) toasts.info(m.add_share_gone());
			waiting = await papers.of(owner);
		} catch {
			waiting = [];
			toasts.error(m.add_store_failed());
		}
		if (share || refused) await goto(resolve('/add'), { replace: true });
	}

	$effect(() => {
		if (!session.me || !writer) return;
		const { searchParams } = page.url;
		const other = owner !== loadedFor;
		const [share, refused] = [searchParams.get('share'), searchParams.get('refused')];
		untrack(() => {
			if (share || refused || other) void load(share, refused);
		});
	});

	async function add(files: File[]) {
		const pages = [];
		for (const file of files) {
			if (await readable(file)) pages.push(newPage(file.name, file));
			else toasts.error(m.add_unreadable({ name: file.name }));
		}
		if (pages.length === 0) return;
		const paper = newPaper(owner, 'camera', pages);
		try {
			await papers.put(paper);
			waiting = [paper, ...(waiting ?? [])];
		} catch {
			toasts.error(m.add_store_failed());
		}
	}

	const replaced = (before: string, paper: Paper) => {
		waiting = (waiting ?? []).map((p) => (p.number === before ? paper : p));
	};

	const ended = (number: string) => {
		waiting = (waiting ?? []).filter((p) => p.number !== number);
	};
</script>

<svelte:head>
	<title>{m.add_page_title()}</title>
</svelte:head>

<div class="page narrow">
	<Heading level={1} size="lg">{m.add_heading()}</Heading>
	{#if !session.me}
		<Skeleton lines={6} />
	{:else if !writer}
		<EmptyState
			icon="lock"
			title={m.add_read_only_title()}
			description={m.add_read_only_description()}
		/>
	{:else if !waiting}
		<Skeleton lines={6} />
	{:else}
		{#each waiting as paper (paper.id)}
			<PaperCard given={paper} onchange={replaced} onend={ended} />
		{:else}
			<Text as="p" tone="muted">{m.add_empty_description()}</Text>
		{/each}
		{#if waiting.length === 0}
		<div class="new">
			<PhotoButton
				camera
				label={m.add_take_photo()}
				variant="primary"
				onfiles={add}
			/>
			<PhotoButton multiple label={m.add_choose()} onfiles={add} />
		</div>
		{/if}
	{/if}
</div>

<style>
	.narrow {
		max-inline-size: 40rem;
	}
	.new {
		display: flex;
		flex-wrap: wrap;
		gap: var(--sp-2);
	}
</style>
