<script lang="ts">
	import {
		Badge,
		Button,
		ConfirmModal,
		EmptyState,
		Field,
		Heading,
		IconButton,
		SectionHeader,
		Select,
		Skeleton,
		Stack,
		Text,
		toasts,
	} from '@dorsk/tsumikit';
	import { untrack } from 'svelte';
	import { resolve } from '$app/paths';
	import {
		ApiError,
		api,
		type Discovery,
		errorMessage,
		type ScanCapabilities,
		type ScanMode,
		type ScanRequest,
		type ScanSession,
		type Scanner,
		scanPageUrl,
	} from '#lib/api';
	import { fileName, formatBytes, pageCount } from '#lib/format';
	import {
		chooseSettings,
		hostLabel,
		MODE_LABEL,
		readSettings,
		scannerKey,
		scannerLabel,
	} from '#lib/scan';
	import { session as login } from '#lib/session.svelte.ts';
	import { canWrite, isAdmin } from '#lib/users';

	const STORAGE = 'violet-scan';
	const uid = $props.id();

	let discovery = $state<Discovery | null>(null);
	let loadError = $state('');
	let refreshing = $state(false);
	let selected = $state('');
	let caps = $state<ScanCapabilities | null>(null);
	let capsError = $state('');
	let capsLoading = $state(false);
	let resolution = $state('');
	let mode = $state<ScanMode | ''>('');
	let source = $state('');
	let current = $state<ScanSession | null>(null);
	let scanning = $state(false);
	let finishing = $state(false);
	let discardOpen = $state(false);

	let optionsFor = '';

	const writer = $derived(canWrite(login.me));
	const admin = $derived(isAdmin(login.me));
	const scanner = $derived(discovery?.scanners.find((s) => scannerKey(s) === selected) ?? null);
	const scannerChoices = $derived(
		(discovery?.scanners ?? []).map((s) => ({ value: scannerKey(s), label: scannerLabel(s) })),
	);
	const resolutionChoices = $derived(
		(caps?.resolutions ?? []).map((dpi) => ({ value: String(dpi), label: `${dpi} dpi` })),
	);
	const modeChoices = $derived(
		(caps?.modes ?? []).map((m) => ({ value: m, label: MODE_LABEL[m] })),
	);
	const sourceChoices = $derived((caps?.sources ?? []).map((s) => ({ value: s, label: s })));
	const pages = $derived(current?.pages ?? []);
	const full = $derived(current !== null && pages.length >= current.max_pages);
	const busy = $derived(scanning || finishing);

	function saved() {
		try {
			return readSettings(localStorage.getItem(STORAGE));
		} catch {
			return null;
		}
	}

	function remember() {
		try {
			localStorage.setItem(
				STORAGE,
				JSON.stringify({
					scanner: selected,
					resolution: resolution ? Number(resolution) : null,
					mode: mode || null,
					source: source || null,
				}),
			);
		} catch {}
	}

	async function load() {
		refreshing = true;
		try {
			const found = await api.scanners();
			discovery = found;
			loadError = '';
			const keys = found.scanners.map(scannerKey);
			if (!keys.includes(selected)) {
				const last = saved()?.scanner;
				selected = last && keys.includes(last) ? last : (keys[0] ?? '');
				await loadOptions();
			}
		} catch (e) {
			loadError = errorMessage(e, 'The scanners could not be listed.');
		} finally {
			refreshing = false;
		}
	}

	async function loadOptions() {
		const target: Scanner | null = scanner;
		optionsFor = selected;
		caps = null;
		capsError = '';
		if (!target) return;
		const key = selected;
		capsLoading = true;
		try {
			const offered = await api.scannerOptions(target.host, target.device);
			if (optionsFor !== key) return;
			const last = saved();
			const pick = chooseSettings(offered, last?.scanner === key ? last : null);
			caps = offered;
			resolution = String(pick.resolution);
			mode = pick.mode ?? '';
			source = pick.source ?? '';
		} catch (e) {
			if (optionsFor === key) capsError = errorMessage(e, 'The scanner did not say what it offers.');
		} finally {
			if (optionsFor === key) capsLoading = false;
		}
	}

	function choose(key: string) {
		selected = key;
		loadOptions();
	}

	$effect(() => {
		if (writer) untrack(load);
	});

	function pageRequest(target: Scanner): ScanRequest {
		return {
			host: target.host,
			device: target.device,
			...(resolution && { resolution: Number(resolution) }),
			...(mode && { mode }),
			...(source && { source }),
		};
	}

	async function ended(id: string) {
		try {
			await api.scanSession(id);
			return false;
		} catch (e) {
			return e instanceof ApiError && e.status === 404;
		}
	}

	async function scanOne() {
		if (!scanner || !caps) return;
		const request = pageRequest(scanner);
		scanning = true;
		try {
			const open = current ?? (await api.startScan());
			current = open;
			current = await api.scanPage(open.id, request);
			remember();
		} catch (e) {
			if (e instanceof ApiError && e.status === 404 && current && (await ended(current.id))) {
				current = null;
				toasts.error('The scan session had ended. Its pages are gone; scan them again.');
			} else {
				toasts.error(errorMessage(e, 'The page could not be scanned.'));
			}
		} finally {
			scanning = false;
		}
	}

	async function finish() {
		if (!current) return;
		finishing = true;
		try {
			const done = await api.finishScan(current.id);
			current = null;
			toasts.ok(`${pageCount(done.pages)} put in the inbox as ${fileName(done.file)}`);
		} catch (e) {
			toasts.error(errorMessage(e, 'The scan could not be saved.'));
		} finally {
			finishing = false;
		}
	}

	async function discard() {
		if (!current) return;
		const id = current.id;
		try {
			await api.discardScan(id);
			current = null;
			toasts.ok('The scanned pages were discarded');
		} catch (e) {
			if (e instanceof ApiError && e.status === 404) current = null;
			else toasts.error(errorMessage(e, 'The scan could not be discarded.'));
		}
	}
</script>

<svelte:head>
	<title>Scan · violet</title>
</svelte:head>

<div class="page narrow">
	<Heading level={1} size="lg">Scan</Heading>

	{#if !login.me}
		<Skeleton lines={6} />
	{:else if !writer}
		<EmptyState
			icon="lock"
			title="Scanning needs write access"
			description="Your account can search and download, not add documents."
		/>
	{:else if loadError && !discovery}
		<EmptyState
			tone="danger"
			icon="alert-circle"
			title="The scanners did not load"
			description={loadError}
			actionLabel="Try again"
			onAction={load}
		/>
	{:else if !discovery}
		<Skeleton lines={6} />
	{:else}
		<Stack gap="var(--sp-2)">
			<SectionHeader
				title="Scanners"
				level={2}
				size="sm"
				count={discovery.scanners.length || undefined}
			>
				{#snippet actions()}
					<IconButton
						icon="retry"
						label="Look for scanners again"
						variant="ghost"
						box="sm"
						disabled={refreshing || busy}
						onclick={load}
					/>
				{/snippet}
			</SectionHeader>

			{#if discovery.scanners.length === 0}
				<EmptyState
					size="compact"
					icon="image"
					title="No scanner found"
					description={discovery.failed.length > 0
						? 'No scanner host answered with a scanner. Check that they are on, then look again.'
						: 'violet only talks to the scanner hosts an admin adds in Settings.'}
				>
					{#snippet action()}
						{#if admin}
							<Button size="sm" href={resolve('/settings')}>Add scanner hosts</Button>
						{/if}
					{/snippet}
				</EmptyState>
			{:else}
				<Field label="Scanner" for="{uid}-scanner">
					<Select
						id="{uid}-scanner"
						bind:value={() => selected, choose}
						options={scannerChoices}
						disabled={busy}
					/>
				</Field>
			{/if}

			{#if discovery.failed.length > 0}
				<ul class="plain-list failed" aria-label="Hosts that did not answer">
					{#each discovery.failed as failure (failure.host)}
						<li>
							<Badge size="xs" tone="warn">{hostLabel(failure.host)}</Badge>
							<Text size="sm" tone="muted" wrap="anywhere">{failure.error}</Text>
						</li>
					{/each}
				</ul>
			{/if}
		</Stack>

		{#if scanner}
			<Stack gap="var(--sp-3)">
				{#if capsError}
					<EmptyState
						size="compact"
						tone="danger"
						icon="alert-circle"
						title="The scanner did not answer"
						description={capsError}
						actionLabel="Try again"
						onAction={loadOptions}
					/>
				{:else if capsLoading || !caps}
					<Skeleton lines={2} />
				{:else}
					<div class="settings">
						<Field label="Resolution" for="{uid}-resolution">
							<Select
								id="{uid}-resolution"
								bind:value={resolution}
								options={resolutionChoices}
								disabled={busy}
							/>
						</Field>
						{#if modeChoices.length > 0}
							<Field label="Mode" for="{uid}-mode">
								<Select id="{uid}-mode" bind:value={mode} options={modeChoices} disabled={busy} />
							</Field>
						{/if}
						{#if sourceChoices.length > 0}
							<Field label="Source" for="{uid}-source">
								<Select
									id="{uid}-source"
									bind:value={source}
									options={sourceChoices}
									disabled={busy}
								/>
							</Field>
						{/if}
					</div>
					<div class="actions">
						<Button variant="primary" loading={scanning} disabled={busy || full} onclick={scanOne}>
							{scanning ? 'Scanning…' : pages.length > 0 ? 'Scan another page' : 'Scan page'}
						</Button>
						{#if scanning}
							<Text size="sm" tone="muted" role="status">
								A page can take a minute or more to come out of the scanner.
							</Text>
						{:else if full}
							<Text size="sm" tone="warn">A scan holds at most {current?.max_pages} pages.</Text>
						{/if}
					</div>
				{/if}
			</Stack>
		{/if}

		{#if current && pages.length > 0}
			<Stack gap="var(--sp-2)">
				<SectionHeader title="Pages" level={2} size="sm" count={pages.length}>
					{#snippet actions()}
						<Button size="sm" variant="danger" disabled={busy} onclick={() => (discardOpen = true)}>
							Discard
						</Button>
						<Button size="sm" variant="primary" loading={finishing} disabled={busy} onclick={finish}>
							Finish
						</Button>
					{/snippet}
				</SectionHeader>
				<Text as="p" tone="muted" size="sm">
					{pageCount(pages.length)} of {current.max_pages}, {formatBytes(current.bytes)} of
					{formatBytes(current.max_bytes)}. Finish puts them in the inbox as one PDF.
				</Text>
				<ol class="plain-list thumbs">
					{#each pages as p (p.number)}
						<li>
							<img
								src={scanPageUrl(current.id, p.number)}
								alt="Scanned page {p.number}"
								width={p.width}
								height={p.height}
								loading="lazy"
							/>
							<Text size="xs" tone="muted">Page {p.number} · {p.dpi} dpi</Text>
						</li>
					{/each}
				</ol>
			</Stack>
		{/if}
	{/if}
</div>

<ConfirmModal
	bind:open={discardOpen}
	title="Discard the scanned pages?"
	message={current ? `The ${pageCount(current.pages.length)} scanned so far are dropped and not put in the inbox.` : ''}
	confirmLabel="Discard"
	tone="danger"
	onconfirm={discard}
/>

<style>
	.narrow {
		max-inline-size: 56rem;
	}
	.failed {
		display: flex;
		flex-direction: column;
		gap: var(--sp-1);
	}
	.failed > li {
		display: flex;
		align-items: baseline;
		gap: var(--sp-2);
	}
	.settings {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(12rem, 1fr));
		gap: var(--sp-3);
	}
	.actions {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--sp-3);
	}
	.thumbs {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(8rem, 1fr));
		gap: var(--sp-3);
	}
	.thumbs > li {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: var(--sp-1);
	}
	.thumbs img {
		inline-size: 100%;
		block-size: auto;
		border: 1px solid var(--border);
		border-radius: var(--radius-sm);
		background: var(--bg-elevated);
	}
</style>
