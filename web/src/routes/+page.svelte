<script lang="ts">
	import {
		Badge,
		Button,
		Drawer,
		EmptyState,
		Input,
		LoadMore,
		mq,
		Skeleton,
		Text,
		toasts,
	} from '@dorsk/tsumikit';
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { api, errorMessage, type Facets, type Hit, type Understood } from '#lib/api';
	import DocumentRow from '#lib/components/DocumentRow.svelte';
	import FacetFilters from '#lib/components/FacetFilters.svelte';
	import PhotoButton from '#lib/components/PhotoButton.svelte';
	import { revision } from '#lib/library';
	import { newPage, newPaper, readable } from '#lib/papers';
	import { papers } from '#lib/papers-db';
	import { m } from '#lib/paraglide/messages.js';
	import {
		activeFilters,
		EMPTY_FILTERS,
		type Filters,
		filtersHref,
		filtersToParams,
		parseFilters,
		toSearchParams,
		understoodChips,
	} from '#lib/query';
	import { session } from '#lib/session.svelte.ts';
	import { canWrite } from '#lib/users';

	const PAGE_SIZE = 20;
	const DEBOUNCE_MS = 250;

	const filters = $derived(parseFilters(page.url.searchParams));
	const queryKey = $derived(filtersToParams(filters).toString());
	const active = $derived(activeFilters(filters));

	let text = $state(untrack(() => filters.q));
	let searchEl = $state<HTMLInputElement | null>(null);
	let listEl = $state<HTMLElement | null>(null);
	let facets = $state<Facets | null>(null);
	let hits = $state<Hit[]>([]);
	let total = $state<number | null>(null);
	let partial = $state(false);
	let understood = $state<Understood | undefined>(undefined);
	let phase = $state<'loading' | 'idle' | 'more' | 'error'>('loading');
	let error = $state('');
	let drawer = $state(false);
	let request = 0;
	let timer: ReturnType<typeof setTimeout> | undefined;

	const href = (next: Filters) => filtersHref(next, resolve('/'));

	function apply(next: Filters, typing = false) {
		clearTimeout(timer);
		goto(href(next), { replace: typing, reset: false });
	}

	function ontext() {
		clearTimeout(timer);
		timer = setTimeout(() => apply({ ...filters, q: text }, true), DEBOUNCE_MS);
	}

	$effect(() => {
		const q = filters.q;
		if (untrack(() => text.trim()) !== q) text = q;
	});

	async function load(offset: number) {
		const id = ++request;
		phase = offset === 0 ? 'loading' : 'more';
		try {
			const result = await api.search(toSearchParams(filters, PAGE_SIZE, offset));
			if (id !== request) return;
			hits = offset === 0 ? result.hits : [...hits, ...result.hits];
			total = result.total;
			partial = result.partial;
			understood = result.understood;
			phase = 'idle';
		} catch (e) {
			if (id !== request) return;
			error = errorMessage(e, m.search_error_fallback());
			phase = 'error';
		}
	}

	$effect(() => {
		queryKey;
		$revision;
		untrack(() => load(0));
	});

	$effect(() => {
		$revision;
		api
			.facets()
			.then((f) => {
				facets = f;
			})
			.catch(() => {});
	});

	const hasMore = $derived(total !== null && hits.length < total);
	const moreState = $derived(
		phase === 'more' ? 'loading' : phase === 'error' ? 'error' : hasMore ? 'idle' : 'done',
	);

	function loadMore() {
		if (phase === 'idle' && hasMore) load(hits.length);
	}

	function autoload(node: HTMLElement) {
		const observer = new IntersectionObserver(
			(entries) => {
				if (entries.some((e) => e.isIntersecting)) loadMore();
			},
			{ rootMargin: '600px' },
		);
		$effect(() => {
			hits.length;
			observer.unobserve(node);
			observer.observe(node);
		});
		return () => observer.disconnect();
	}

	function onkeydown(e: KeyboardEvent) {
		const target = e.target as HTMLElement;
		const editing = target.closest('input, textarea, select, [contenteditable="true"]');
		if (e.key === '/' && !editing && !e.metaKey && !e.ctrlKey && !e.altKey) {
			e.preventDefault();
			searchEl?.focus();
			searchEl?.select();
			return;
		}
		if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
		const rows = [...(listEl?.querySelectorAll<HTMLElement>('[data-result]') ?? [])];
		const at = rows.indexOf(target.closest<HTMLElement>('[data-result]') as HTMLElement);
		if (target === searchEl && e.key === 'ArrowDown') {
			e.preventDefault();
			rows[0]?.focus();
		} else if (at >= 0) {
			e.preventDefault();
			if (e.key === 'ArrowUp' && at === 0) searchEl?.focus();
			else rows[at + (e.key === 'ArrowDown' ? 1 : -1)]?.focus();
		}
	}

	const writer = $derived(canWrite(session.me));
	const owner = $derived(session.me?.name ?? '');
	let unfiled = $state(0);

	$effect(() => {
		if (!session.me || !writer) return;
		papers.of(owner).then(
			(waiting) => {
				unfiled = waiting.length;
			},
			() => {},
		);
	});

	async function photographed([file]: File[]) {
		if (!file) return;
		if (!(await readable(file))) return toasts.error(m.add_unreadable({ name: file.name }));
		try {
			await papers.put(newPaper(owner, 'camera', [newPage(file.name, file)]));
			await goto(resolve('/add'));
		} catch {
			toasts.error(m.add_store_failed());
		}
	}

	const filtering = $derived(queryKey !== '');
	const read = $derived(understoodChips(understood, filters.q));
	const heading = $derived(
		total === null
			? ''
			: partial
				? m.search_heading_partial({ count: total })
				: filtering
					? m.search_heading_filtered({ count: total })
					: m.search_heading_all({ count: total }),
	);
</script>

<svelte:head>
	<title>{filters.q ? m.search_title_query({ query: filters.q }) : 'violet'}</title>
</svelte:head>

<svelte:window {onkeydown} />

<div class="page search">
	{#if mq.lg}
		<aside class="facets" aria-label={m.search_filters_label()}>
			<FacetFilters {filters} {facets} onchange={(next) => apply(next)} />
		</aside>
	{/if}
	<section class="results" aria-label={m.search_results_label()}>
		<div class="searchbar">
			<Input
				enterkeyhint="search"
				icon="search"
				grow
				clearable
				autocomplete="off"
				spellcheck={false}
				placeholder={m.search_input_placeholder()}
				aria-label={m.search_input_label()}
				aria-keyshortcuts="/"
				bind:value={text}
				bind:el={searchEl}
				oninput={ontext}
				onclear={() => apply({ ...filters, q: '' }, true)}
				onenter={() => apply({ ...filters, q: text }, true)}
			/>
			{#if !mq.lg}
				<Button onclick={() => (drawer = true)} count={active.length || undefined}>
					{m.search_filters_label()}
				</Button>
			{/if}
			{#if writer}
				<PhotoButton camera variant="primary" label={m.add_photo()} onfiles={photographed} />
			{/if}
		</div>
		{#if unfiled > 0}
			<div class="unfiled">
				<Text size="sm">{m.add_waiting({ count: unfiled })}</Text>
				<Button size="sm" href={resolve('/add')}>{m.add_waiting_show()}</Button>
			</div>
		{/if}

		<div class="summary" aria-live="polite">
			<Text tone="muted" size="sm">{heading}</Text>
			{#each read as chip (chip.key)}
				<Badge
					size="sm"
					tone="violet"
					removable
					title={m.search_chip_read_title()}
					actionLabel={m.search_chip_as_words({ label: chip.label })}
					onremove={() => apply({ ...filters, q: chip.q })}
				>
					{chip.label}
				</Badge>
			{/each}
			{#each active as f (f.key)}
				<Badge
					size="sm"
					removable
					actionLabel={m.search_remove_filter({ label: f.label })}
					onremove={() => apply(f.cleared)}
				>
					{f.label}
				</Badge>
			{/each}
			{#if active.length > 1}
				<Button variant="link" size="sm" href={href({ ...EMPTY_FILTERS, q: filters.q })}>
					{m.search_clear_filters()}
				</Button>
			{/if}
		</div>

		{#if phase === 'loading' && hits.length === 0}
			<ul class="plain-list" aria-busy="true" aria-label={m.search_loading_label()}>
				{#each { length: 8 } as _, i (i)}
					<li class="placeholder">
						<Skeleton width="3.25rem" aspect="210/297" />
						<div><Skeleton lines={3} /></div>
					</li>
				{/each}
			</ul>
		{:else if phase === 'error' && hits.length === 0}
			<EmptyState
				tone="danger"
				icon="alert-circle"
				title={m.search_error_title()}
				description={m.search_error_description({ error })}
				actionLabel={m.search_try_again()}
				onAction={() => load(0)}
			/>
		{:else if hits.length === 0 && filtering}
			<EmptyState
				icon="search"
				title={m.search_no_match_title()}
				description={m.search_no_match_description()}
			>
				{#snippet action()}
					<Button href={resolve('/')}>{m.search_show_all_documents()}</Button>
				{/snippet}
			</EmptyState>
		{:else if hits.length === 0}
			<EmptyState
				icon="folder"
				title={m.search_empty_title()}
				description={m.search_empty_description()}
			>
				{#snippet action()}
					<Button href={resolve('/status')}>{m.search_upload_files()}</Button>
				{/snippet}
			</EmptyState>
		{:else}
			<ul class="plain-list list" bind:this={listEl} aria-busy={phase === 'loading'}>
				{#each hits as hit (hit.id)}
					<li><DocumentRow {hit} /></li>
				{/each}
			</ul>
			<div {@attach autoload}>
				{#if hasMore || phase === 'error'}
					<LoadMore
						state={moreState}
						onload={() => (phase === 'error' ? load(hits.length) : loadMore())}
						label={m.search_show_more()}
					/>
				{/if}
			</div>
		{/if}
	</section>
</div>

{#if !mq.lg}
	<Drawer bind:open={drawer} side="bottom" title={m.search_filters_label()}>
		<FacetFilters {filters} {facets} onchange={(next) => apply(next)} />
		{#snippet footer()}
			<Button href={href({ ...EMPTY_FILTERS, q: filters.q })} disabled={active.length === 0}>
				{m.search_clear()}
			</Button>
			<Button variant="primary" onclick={() => (drawer = false)}>
				{total === null ? m.search_drawer_show_pending() : m.search_drawer_show({ count: total })}
			</Button>
		{/snippet}
	</Drawer>
{/if}

<style>
	.search {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		align-items: start;
	}
	.facets {
		position: sticky;
		top: calc(var(--header-h) + var(--safe-top) + var(--sp-4));
		max-block-size: calc(100dvh - var(--header-h) - var(--safe-top) - var(--sp-8));
		overflow-y: auto;
	}
	.results {
		display: flex;
		flex-direction: column;
		gap: var(--sp-3);
		min-inline-size: 0;
	}
	.searchbar {
		display: flex;
		gap: var(--sp-2);
	}
	.unfiled {
		display: flex;
		align-items: center;
		gap: var(--sp-2);
	}
	.summary {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--sp-2);
		min-block-size: 1.75rem;
	}
	.list {
		display: flex;
		flex-direction: column;
	}
	.list > li + li {
		border-block-start: 1px solid var(--border);
	}
	.placeholder {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr);
		gap: var(--sp-3);
		padding: var(--sp-3);
	}
	@media (min-width: 64rem) {
		.search {
			grid-template-columns: 17rem minmax(0, 1fr);
			column-gap: var(--sp-8);
		}
	}
</style>
