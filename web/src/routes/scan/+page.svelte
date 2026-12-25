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
	import { onDestroy, untrack } from 'svelte';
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
	import { m } from '#lib/paraglide/messages.js';
	import {
		chooseSettings,
		forgetOpenScan,
		hostLabel,
		keepOpenScan,
		MODE_LABEL,
		openScan,
		readSettings,
		scannerKey,
		scannerLabel,
	} from '#lib/scan';
	import { session as login } from '#lib/session.svelte.ts';
	import { canWrite, isAdmin } from '#lib/users';

	const STORAGE = 'violet-scan';
	const POLL_MS = 2000;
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
	let left = false;

	onDestroy(() => {
		left = true;
	});

	const writer = $derived(canWrite(login.me));
	const admin = $derived(isAdmin(login.me));
	const scanner = $derived(discovery?.scanners.find((s) => scannerKey(s) === selected) ?? null);
	const scannerChoices = $derived(
		(discovery?.scanners ?? []).map((s) => ({ value: scannerKey(s), label: scannerLabel(s) })),
	);
	const resolutionChoices = $derived(
		(caps?.resolutions ?? []).map((dpi) => ({ value: String(dpi), label: m.scan_resolution_dpi({ dpi }) })),
	);
	const modeChoices = $derived(
		(caps?.modes ?? []).map((choice) => ({ value: choice, label: MODE_LABEL[choice] })),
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

	/** Shows the scan left open and waits for the page that was being scanned then. */
	async function resume() {
		current = await openScan(api.scanSession);
		if (current?.scanning) void follow();
	}

	async function follow() {
		scanning = true;
		try {
			while (current?.scanning) {
				await new Promise((done) => setTimeout(done, POLL_MS));
				if (left) return;
				current = await openScan(api.scanSession);
			}
		} catch (e) {
			toasts.error(errorMessage(e, m.scan_page_failed()));
		} finally {
			scanning = false;
		}
	}

	async function load() {
		refreshing = true;
		try {
			if (!discovery) await resume();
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
			loadError = errorMessage(e, m.scan_list_failed());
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
			resolution = pick.resolution === null ? '' : String(pick.resolution);
			mode = pick.mode ?? '';
			source = pick.source ?? '';
		} catch (e) {
			if (optionsFor === key) capsError = errorMessage(e, m.scan_options_failed());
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
			keepOpenScan(open.id);
			current = await api.scanPage(open.id, request);
			remember();
		} catch (e) {
			if (e instanceof ApiError && e.status === 404 && current && (await ended(current.id))) {
				forgetOpenScan(current.id);
				current = null;
				toasts.error(m.scan_session_ended());
			} else {
				toasts.error(errorMessage(e, m.scan_page_failed()));
			}
		} finally {
			scanning = false;
		}
	}

	async function finish() {
		if (!current) return;
		finishing = true;
		try {
			const { id } = current;
			const done = await api.finishScan(id);
			forgetOpenScan(id);
			current = null;
			toasts.ok(m.scan_finished({ pages: pageCount(done.pages), file: fileName(done.file) }));
		} catch (e) {
			toasts.error(errorMessage(e, m.scan_finish_failed()));
		} finally {
			finishing = false;
		}
	}

	async function discard() {
		if (!current) return;
		const id = current.id;
		try {
			await api.discardScan(id);
			forgetOpenScan(id);
			current = null;
			toasts.ok(m.scan_discarded());
		} catch (e) {
			if (e instanceof ApiError && e.status === 404) {
				forgetOpenScan(id);
				current = null;
			} else toasts.error(errorMessage(e, m.scan_discard_failed()));
		}
	}
</script>

<svelte:head>
	<title>{m.scan_page_title()}</title>
</svelte:head>

<div class="page narrow">
	<Heading level={1} size="lg">{m.scan_heading()}</Heading>

	{#if !login.me}
		<Skeleton lines={6} />
	{:else if !writer}
		<EmptyState
			icon="lock"
			title={m.scan_read_only_title()}
			description={m.scan_read_only_description()}
		/>
	{:else if loadError && !discovery}
		<EmptyState
			tone="danger"
			icon="alert-circle"
			title={m.scan_load_error_title()}
			description={loadError}
			actionLabel={m.scan_try_again()}
			onAction={load}
		/>
	{:else if !discovery}
		<Skeleton lines={6} />
	{:else}
		<Stack gap="var(--sp-2)">
			<SectionHeader
				title={m.scan_scanners_title()}
				level={2}
				size="sm"
				count={discovery.scanners.length || undefined}
			>
				{#snippet actions()}
					<IconButton
						icon="retry"
						label={m.scan_look_again()}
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
					title={m.scan_none_title()}
					description={discovery.failed.length > 0
						? m.scan_none_hosts_failed()
						: m.scan_none_no_hosts()}
				>
					{#snippet action()}
						{#if admin}
							<Button size="sm" href={resolve('/settings')}>{m.scan_add_hosts()}</Button>
						{/if}
					{/snippet}
				</EmptyState>
			{:else}
				<Field label={m.scan_scanner_label()} for="{uid}-scanner">
					<Select
						id="{uid}-scanner"
						bind:value={() => selected, choose}
						options={scannerChoices}
						disabled={busy}
					/>
				</Field>
			{/if}

			{#if discovery.failed.length > 0}
				<ul class="plain-list failed" aria-label={m.scan_failed_hosts_label()}>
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
						title={m.scan_options_error_title()}
						description={capsError}
						actionLabel={m.scan_try_again()}
						onAction={loadOptions}
					/>
				{:else if capsLoading || !caps}
					<Skeleton lines={2} />
				{:else}
					<div class="settings">
						<Field label={m.scan_resolution_label()} for="{uid}-resolution">
							<Select
								id="{uid}-resolution"
								bind:value={resolution}
								options={resolutionChoices}
								disabled={busy}
							/>
						</Field>
						{#if modeChoices.length > 0}
							<Field label={m.scan_mode_label()} for="{uid}-mode">
								<Select id="{uid}-mode" bind:value={mode} options={modeChoices} disabled={busy} />
							</Field>
						{/if}
						{#if sourceChoices.length > 0}
							<Field label={m.scan_source_label()} for="{uid}-source">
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
							{scanning
								? m.scan_scanning()
								: pages.length > 0
									? m.scan_another_page()
									: m.scan_page_button()}
						</Button>
						{#if scanning}
							<Text size="sm" tone="muted" role="status">
								{m.scan_slow_hint()}
							</Text>
						{:else if full}
							<Text size="sm" tone="warn">
							{m.scan_full({ max: current?.max_pages ?? '' })}
						</Text>
						{/if}
					</div>
				{/if}
			</Stack>
		{/if}

		{#if current && pages.length > 0}
			<Stack gap="var(--sp-2)">
				<SectionHeader title={m.scan_pages_title()} level={2} size="sm" count={pages.length}>
					{#snippet actions()}
						<Button size="sm" variant="danger" disabled={busy} onclick={() => (discardOpen = true)}>
							{m.scan_discard()}
						</Button>
						<Button size="sm" variant="primary" loading={finishing} disabled={busy} onclick={finish}>
							{m.scan_finish()}
						</Button>
					{/snippet}
				</SectionHeader>
				<Text as="p" tone="muted" size="sm">
					{m.scan_progress({
						pages: pageCount(pages.length),
						max: current.max_pages,
						bytes: formatBytes(current.bytes),
						maxBytes: formatBytes(current.max_bytes),
					})}
				</Text>
				<ol class="plain-list thumbs">
					{#each pages as p (p.number)}
						<li>
							<img
								src={scanPageUrl(current.id, p.number)}
								alt={m.scan_page_alt({ number: p.number })}
								width={p.width}
								height={p.height}
								loading="lazy"
							/>
							<Text size="xs" tone="muted">{m.scan_page_caption({ number: p.number, dpi: p.dpi })}</Text>
						</li>
					{/each}
				</ol>
			</Stack>
		{/if}
	{/if}
</div>

<ConfirmModal
	bind:open={discardOpen}
	title={m.scan_discard_title()}
	message={current ? m.scan_discard_message({ pages: pageCount(current.pages.length) }) : ''}
	confirmLabel={m.scan_discard()}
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
		border-radius: var(--r-sm);
		background: var(--bg-elevated);
	}
</style>
