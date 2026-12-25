<script lang="ts">
	import {
		Badge,
		Button,
		ConfirmModal,
		EmptyState,
		Heading,
		IconButton,
		Link,
		Menu,
		type MenuItem,
		Skeleton,
		Text,
		toasts,
	} from '@dorsk/tsumikit';
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import {
		ApiError,
		api,
		type Changed,
		type Document,
		type DocumentPatch,
		errorMessage,
		type Facets,
		fileUrl,
	} from '#lib/api';
	import MergeDialog from '#lib/components/MergeDialog.svelte';
	import MetadataPanel from '#lib/components/MetadataPanel.svelte';
	import PageView from '#lib/components/PageView.svelte';
	import SplitDialog from '#lib/components/SplitDialog.svelte';
	import { changeDocument } from '#lib/document';
	import { fileName, formatDate } from '#lib/format';
	import { revision } from '#lib/library';
	import { m } from '#lib/paraglide/messages.js';
	import { announce } from '#lib/undo';

	const id = $derived(page.params.id ?? '');

	let doc = $state<Document | null>(null);
	let facets = $state<Facets | null>(null);
	let problem = $state<{ missing: boolean; message: string } | null>(null);
	let textPages = $state<number[]>([]);
	let changing = $state<string[]>([]);
	let splitting = $state(false);
	let merging = $state(false);
	let deleting = $state(false);
	let deletingPage = $state<number | null>(null);
	let confirmPage = $state(false);

	const busy = $derived(changing.includes(id));
	const sidecar = $derived(doc?.sidecar);
	const pages = $derived(sidecar?.pages ?? []);
	const version = $derived(sidecar?.sha256.slice(0, 12) ?? '');
	const allText = $derived(pages.length > 0 && textPages.length === pages.length);

	async function load(target: string) {
		if (doc?.sidecar.id !== target) {
			doc = null;
			textPages = [];
		}
		problem = null;
		try {
			const loaded = await api.document(target);
			if (target !== id) return;
			doc = loaded;
			textPages = textPages.filter((n) => n <= loaded.sidecar.pages.length);
		} catch (e) {
			if (target !== id) return;
			problem = {
				missing: e instanceof ApiError && e.status === 404,
				message: errorMessage(e, m.document_load_failed()),
			};
		}
	}

	$effect(() => {
		$revision;
		const target = id;
		untrack(() => load(target));
	});

	function loadFacets() {
		api
			.facets()
			.then((f) => {
				facets = f;
			})
			.catch(() => {});
	}

	$effect(() => {
		$revision;
		loadFacets();
	});

	const undoable = {
		undo: (entry: string) => api.undo(entry),
		show: (message: string, options: Parameters<typeof toasts.show>[1]) =>
			toasts.show(message, options),
	};

	const refresh = () => revision.update((n) => n + 1);

	const reopen = (target: string) => async () => {
		if (page.params.id === target) refresh();
		else await goto(resolve('/documents/[id]', { id: target }));
	};

	const change = (action: (target: string) => Promise<Changed<Document>>) =>
		changeDocument(
			id,
			() => id,
			action,
			(changed) => {
				doc = changed;
				textPages = textPages.filter((n) => n <= changed.sidecar.pages.length);
			},
		);

	async function save(patch: DocumentPatch) {
		const entry = await change((target) => api.update(target, patch));
		loadFacets();
		announce(undoable, m.document_saved(), entry, refresh);
	}

	async function run(action: (target: string) => Promise<Changed<Document>>, done: string) {
		const target = id;
		changing = [...changing, target];
		try {
			const entry = await change(action);
			announce(undoable, done, entry, refresh);
		} catch (e) {
			toasts.error(errorMessage(e, m.document_change_failed()));
		} finally {
			changing = changing.filter((other) => other !== target);
		}
	}

	const rotate = (numbers: number[], degrees: 90 | 270) =>
		run(
			(target) => api.rotate(target, numbers, degrees),
			numbers.length === 1
				? m.document_page_rotated({ page: String(numbers[0]) })
				: m.document_all_pages_rotated(),
		);

	async function readAgain() {
		toasts.show(m.document_reading_again(), { tone: 'info' });
		await run((target) => api.reanalyze(target), m.document_read_again_done());
		loadFacets();
	}

	async function deletePage() {
		const n = deletingPage;
		if (n === null) return;
		const target = id;
		const entry = await change(() => api.deletePages(target, [n]));
		if (target === id) textPages = [];
		announce(undoable, m.document_page_deleted({ page: n }), entry, refresh);
	}

	async function split(groups: number[][]) {
		const target = id;
		const { entry, documents } = await api.split(target, groups);
		announce(
			undoable,
			m.document_split_done({ count: documents.length }),
			entry,
			reopen(target),
		);
		const first = documents[0];
		await goto(first ? resolve('/documents/[id]', { id: first }) : resolve('/'));
	}

	async function merge(ids: string[]) {
		const target = id;
		const merged = await api.merge(ids);
		announce(
			undoable,
			m.document_merge_done({ count: ids.length }),
			merged.entry,
			reopen(target),
		);
		await goto(resolve('/documents/[id]', { id: merged.sidecar.id }));
	}

	async function remove() {
		const target = id;
		const { entry } = await api.remove(target);
		announce(undoable, m.document_deleted(), entry, reopen(target));
		await goto(resolve('/'));
	}

	function download() {
		if (!doc) return;
		const a = document.createElement('a');
		a.href = fileUrl(id);
		a.download = fileName(doc.path);
		a.click();
	}

	function toggleText(n: number) {
		textPages = textPages.includes(n) ? textPages.filter((p) => p !== n) : [...textPages, n];
	}

	const menu = $derived<MenuItem[]>([
		{ label: m.document_menu_split(), icon: 'fork', disabled: pages.length < 2, onselect: () => {
				splitting = true;
			} },
		{ label: m.document_menu_merge(), icon: 'git-merge', onselect: () => {
				merging = true;
			} },
		{
			label: m.document_menu_rotate_all(),
			icon: 'retry',
			disabled: busy,
			onselect: () => {
				rotate(
					pages.map((p) => p.number),
					90,
				);
			},
		},
		{ label: m.document_menu_read_again(), icon: 'eye', disabled: busy, onselect: readAgain },
		{ label: m.document_menu_download(), icon: 'download', onselect: download },
		{ label: m.document_menu_delete(), icon: 'trash', danger: true, onselect: () => {
				deleting = true;
			} },
	]);
</script>

<svelte:head>
	<title>{sidecar ? m.document_page_title({ title: sidecar.title }) : 'violet'}</title>
</svelte:head>

<div class="page">
	{#if problem}
		<EmptyState
			tone="danger"
			icon="alert-circle"
			title={problem.missing ? m.document_missing_title() : m.document_load_error_title()}
			description={problem.missing
				? m.document_missing_description()
				: m.document_load_error_description({ error: problem.message })}
		>
			{#snippet action()}
				{#if problem?.missing}
					<Button variant="primary" href={resolve('/activity')}>{m.document_open_activity()}</Button>
				{:else}
					<Button variant="primary" onclick={() => load(id)}>{m.document_try_again()}</Button>
				{/if}
				<Button href={resolve('/')}>{m.document_back_to_search()}</Button>
			{/snippet}
		</EmptyState>
	{:else}
		<header class="top">
			<IconButton
				icon="back"
				label={m.document_back_to_search()}
				variant="ghost"
				onclick={() => (history.length > 1 ? history.back() : goto(resolve('/')))}
			/>
			<div class="titles">
				{#if sidecar}
					<Heading level={1} size="lg" wrap="anywhere">{sidecar.title}</Heading>
					<Text tone="muted" size="sm">
						{[sidecar.issuer, formatDate(sidecar.date)].filter(Boolean).join(' · ')}
					</Text>
					{#if doc && doc.duplicates.length > 0}
						<div class="duplicates">
							<Badge size="sm" tone="warn" icon="copy">{m.document_possible_duplicate()}</Badge>
							{#each doc.duplicates as other, i (other)}
								<Link href={resolve('/documents/[id]', { id: other })}>
									{doc.duplicates.length === 1
										? m.document_open_other_copy()
										: m.document_copy_number({ number: i + 1 })}
								</Link>
							{/each}
							<Link href={resolve('/duplicates')}>{m.document_review_duplicates()}</Link>
						</div>
					{/if}
				{:else}
					<Skeleton width="60%" height="1.75rem" />
					<Skeleton width="30%" />
				{/if}
			</div>
			{#if sidecar}
				<div class="actions">
					<Button
						control
						pressed={allText}
						onclick={() => (textPages = allText ? [] : pages.map((p) => p.number))}
					>
						{m.document_text_toggle()}
					</Button>
					<Button control href={fileUrl(id)} target="_blank" rel="noopener">{m.document_open_file()}</Button>
					<Menu
						label={m.document_more_actions()}
						items={menu}
						placement="bottom-end"
						variant="default"
						control
					>
						{#snippet trigger()}{m.document_more()}{/snippet}
					</Menu>
				</div>
			{/if}
		</header>

		<div class="body">
			<div class="sheets">
				{#if doc && sidecar}
					{#each pages as p (p.number)}
						<PageView
							{id}
							page={p}
							total={pages.length}
							{version}
							showText={textPages.includes(p.number)}
							{busy}
							onrotate={(degrees) => rotate([p.number], degrees)}
							ondelete={() => {
								deletingPage = p.number;
								confirmPage = true;
							}}
							ontext={() => toggleText(p.number)}
						/>
					{/each}
				{:else}
					<Skeleton aspect="210/297" />
				{/if}
			</div>
			<aside class="panel">
				{#if doc}
					<MetadataPanel {doc} {facets} onsave={save} />
				{:else}
					<Skeleton lines={8} />
				{/if}
			</aside>
		</div>
	{/if}
</div>

{#if doc && sidecar}
	<SplitDialog bind:open={splitting} {id} pages={pages.length} {version} onsplit={split} />
	<MergeDialog bind:open={merging} {id} title={sidecar.title} onmerge={merge} />
	<ConfirmModal
		bind:open={deleting}
		title={m.document_delete_title()}
		message={m.document_delete_message({ title: sidecar.title })}
		tone="danger"
		confirmLabel={m.document_delete_confirm()}
		onconfirm={remove}
	/>
	<ConfirmModal
		bind:open={confirmPage}
		title={m.document_delete_page_title({ page: String(deletingPage) })}
		message={m.document_delete_page_message()}
		tone="danger"
		confirmLabel={m.document_delete_page_confirm()}
		onconfirm={deletePage}
	/>
{/if}

<style>
	.top {
		display: flex;
		align-items: flex-start;
		gap: var(--sp-2);
	}
	.titles {
		display: flex;
		flex-direction: column;
		gap: var(--sp-1);
		flex: 1;
		min-inline-size: 0;
	}
	.actions {
		display: flex;
		gap: var(--sp-2);
		flex: none;
	}
	.duplicates {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--sp-1) var(--sp-3);
		font-size: var(--fs-sm);
	}
	.body {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--sp-6);
		align-items: start;
	}
	.sheets {
		display: flex;
		flex-direction: column;
		gap: var(--sp-6);
		min-inline-size: 0;
		order: 2;
	}
	.panel {
		min-inline-size: 0;
	}
	@media (max-width: 39.999rem) {
		.top {
			flex-wrap: wrap;
		}
		.actions {
			inline-size: 100%;
			justify-content: flex-end;
		}
	}
	@media (min-width: 64rem) {
		.body {
			grid-template-columns: minmax(0, 1fr) 23rem;
			column-gap: var(--sp-8);
		}
		.sheets {
			order: 0;
			max-inline-size: 52rem;
		}
		.panel {
			position: sticky;
			top: calc(var(--header-h) + var(--safe-top) + var(--sp-4));
			max-block-size: calc(100dvh - var(--header-h) - var(--safe-top) - var(--sp-8));
			overflow-y: auto;
		}
	}
</style>
