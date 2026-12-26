<script lang="ts">
	import { Button, Callout, Card, ConfirmModal, IconButton, Text, toasts } from '@dorsk/tsumikit';
	import { onMount } from 'svelte';
	import { api } from '#lib/api';
	import PhotoButton from '#lib/components/PhotoButton.svelte';
	import { formatBytes } from '#lib/format';
	import {
		ask,
		isPicture,
		newPage,
		type Outcome,
		type Page,
		type Paper,
		readable,
		render,
		send,
		takeBack,
		throwAway,
		turned,
	} from '#lib/papers';
	import { papers } from '#lib/papers-db';
	import { m } from '#lib/paraglide/messages.js';

	let { given, onchange, onend }: {
		given: Paper;
		onchange: (before: string, paper: Paper) => void;
		onend: (number: string) => void;
	} = $props();

	let busy = $state(false);
	let filing = $state(false);
	let refused = $state('');
	let throwing = $state(false);

	const inDoubt = $derived(given.sent !== null && !filing);

	function shown(node: HTMLImageElement, blob: Blob) {
		const url = URL.createObjectURL(blob);
		node.src = url;
		return { destroy: () => URL.revokeObjectURL(url) };
	}

	function settle(before: string, outcome: Outcome | { state: 'gone' }, taking = false): Paper | null {
		if (outcome.state === 'filed') {
			toasts.ok(taking ? m.add_was_filed() : m.add_filed_toast());
			onend(before);
			return null;
		}
		if (outcome.state === 'gone') {
			onend(before);
			return null;
		}
		onchange(before, outcome.paper);
		if (outcome.state === 'doubt') return null;
		refused = outcome.reason;
		return outcome.paper;
	}

	async function doing<T>(work: () => Promise<T>): Promise<T | undefined> {
		busy = true;
		try {
			return await work();
		} catch {
			toasts.error(m.add_store_failed());
		} finally {
			busy = false;
		}
	}

	onMount(() => {
		if (given.sent) void doing(async () => settle(given.number, await ask(api, papers, given)));
	});

	/** What was sent under a number stays as it is: changing it takes the number back first. */
	const change = (pages: (now: Page[]) => Page[]) =>
		doing(async () => {
			const before = given.number;
			const open = settle(before, await takeBack(api, papers, given), true);
			if (!open) return;
			const next = { ...open, pages: pages(open.pages) };
			await papers.put(next);
			refused = '';
			onchange(open.number, next);
		});

	async function add(files: File[]) {
		const good: Page[] = [];
		for (const file of files) {
			if (await readable(file)) good.push(newPage(file.name, file));
			else toasts.error(m.add_unreadable({ name: file.name }));
		}
		if (good.length > 0) await change((now) => [...now, ...good]);
	}

	async function retake(old: string, [file]: File[]) {
		if (!file) return;
		if (!(await readable(file))) return toasts.error(m.add_unreadable({ name: file.name }));
		await change((now) => now.map((p) => (p.id === old ? newPage(file.name, file) : p)));
	}

	const file = () =>
		doing(async () => {
			filing = true;
			refused = '';
			try {
				settle(given.number, await send(api, papers, given, render));
			} finally {
				filing = false;
			}
		});

	const discard = () =>
		doing(async () => {
			settle(given.number, await throwAway(api, papers, given), true);
		});
</script>

<Card>
	{#if given.from === 'share'}
		<Text size="sm" tone="muted">{m.add_from_share()}</Text>
	{/if}
	<ol class="plain-list pages">
		{#each given.pages as page, i (page.id)}
			<li>
				{#if isPicture(page.blob)}
					<div class="look">
						<img
							use:shown={page.blob}
							alt={m.add_page_alt({ number: i + 1 })}
							style:rotate="{page.turn}deg"
						/>
					</div>
				{:else}
					<div class="other">
						<Text weight="medium" wrap="anywhere">{page.name}</Text>
						<Text size="sm" tone="muted">{formatBytes(page.blob.size)}</Text>
					</div>
				{/if}
				<div class="tools">
					{#if isPicture(page.blob)}
						<Button
							size="sm"
							variant="ghost"
							aria-label={m.add_turn({ number: i + 1 })}
							disabled={busy}
							onclick={() =>
								change((now) =>
									now.map((p) => (p.id === page.id ? { ...p, turn: turned(p.turn) } : p)),
								)}
						>
							{m.add_turn_short()}
						</Button>
						{#if given.from === 'camera'}
							<PhotoButton
								camera
								small
								label={m.add_retake()}
								disabled={busy}
								onfiles={(files) => retake(page.id, files)}
							/>
						{/if}
					{/if}
					{#if given.pages.length > 1}
						<IconButton
							icon="trash"
							label={m.add_remove({ number: i + 1 })}
							disabled={busy}
							onclick={() => change((now) => now.filter((p) => p.id !== page.id))}
						/>
					{/if}
				</div>
			</li>
		{/each}
	</ol>
	{#if inDoubt && !busy}
		<Callout tone="warn" title={m.add_doubt_title()}>{m.add_doubt_body()}</Callout>
	{:else if refused}
		<Callout tone="danger" title={m.add_kept_title()}>
			{m.add_kept_body({ reason: refused })}
		</Callout>
	{/if}

	<div class="actions bar">
		<Button variant="ghost" disabled={busy} onclick={() => (throwing = true)}>
			{m.add_throw_away()}
		</Button>
		{#if !inDoubt}
			<PhotoButton camera label={m.add_another_page()} onfiles={add} disabled={busy} />
		{/if}
		<Button variant="primary" loading={filing} disabled={busy} onclick={file}>
			{filing ? m.add_filing() : inDoubt ? m.add_try_again() : m.add_file()}
		</Button>
	</div>
</Card>

<ConfirmModal
	bind:open={throwing}
	title={m.add_throw_title()}
	message={m.add_throw_body()}
	confirmLabel={m.add_throw_away()}
	tone="danger"
	onconfirm={discard}
/>

<style>
	.pages {
		display: flex;
		flex-direction: column;
		gap: var(--sp-3);
	}
	.look {
		display: grid;
		place-items: center;
		aspect-ratio: 1;
		max-block-size: 60dvh;
		inline-size: 100%;
		overflow: hidden;
		background: var(--bg-elevated);
		border-radius: var(--r-sm);
	}
	.look img {
		max-inline-size: 100%;
		max-block-size: 100%;
		min-block-size: 0;
		object-fit: contain;
	}
	.other {
		display: flex;
		flex-direction: column;
		padding: var(--sp-3);
		background: var(--bg-elevated);
		border-radius: var(--r-sm);
	}
	.tools,
	.actions {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: var(--sp-2);
		padding-block-start: var(--sp-2);
	}
	.bar {
		position: sticky;
		inset-block-end: 0;
		padding-block: var(--sp-2) calc(var(--sp-2) + var(--safe-bottom, 0px));
		background: var(--surface-fill);
	}
</style>
