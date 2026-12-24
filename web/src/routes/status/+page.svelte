<script lang="ts">
	import {
		AutoGrid,
		Badge,
		Button,
		Callout,
		Dropzone,
		EmptyState,
		Heading,
		Metric,
		SectionHeader,
		Skeleton,
		Stack,
		Text,
		Timestamp,
		toasts,
	} from '@dorsk/tsumikit';
	import { resolve } from '$app/paths';
	import { api, errorMessage, type MailStatus, type ProcessedMail, type Status } from '#lib/api';
	import { documentCount } from '#lib/duplicates';
	import { m } from '#lib/paraglide/messages.js';

	const POLL_MS = 5000;

	let status = $state<Status | null>(null);
	let error = $state('');
	let uploading = $state(0);
	let mail = $state<MailStatus | null>(null);
	let retrying = $state<number[]>([]);
	let duplicates = $state<{ pairs: number; documents: number } | null>(null);

	async function loadDuplicates() {
		try {
			const { pairs } = await api.duplicates();
			duplicates = { pairs: pairs.length, documents: documentCount(pairs) };
		} catch {
			duplicates = null;
		}
	}

	async function loadMail() {
		try {
			mail = await api.mail();
		} catch {
			mail = null;
		}
	}

	async function load() {
		const mailing = loadMail();
		const checking = loadDuplicates();
		try {
			status = await api.status();
			error = '';
		} catch (e) {
			error = errorMessage(e, m.inbox_load_failed());
		}
		await Promise.all([mailing, checking]);
	}

	async function retry(item: ProcessedMail) {
		retrying = [...retrying, item.id];
		try {
			await api.reprocessMail(item.id);
			toasts.ok(m.inbox_mail_retry_started({ account: item.account }));
			await loadMail();
		} catch (e) {
			toasts.error(errorMessage(e, m.inbox_mail_retry_failed()));
		} finally {
			retrying = retrying.filter((id) => id !== item.id);
		}
	}

	const mailTone = { ingested: 'ok', skipped: undefined, failed: 'danger' } as const;
	const mailLabel = {
		ingested: m.inbox_mail_filed(),
		skipped: m.inbox_mail_skipped(),
		failed: m.inbox_mail_failed(),
	};
	const mailNote = m.inbox_mail_note({ settings: '\u0000' }).split('\u0000');

	$effect(() => {
		load();
		const timer = setInterval(() => {
			if (document.visibilityState === 'visible') load();
		}, POLL_MS);
		return () => clearInterval(timer);
	});

	async function upload(files: File[]) {
		if (files.length === 0) return;
		uploading += files.length;
		try {
			const { queued } = await api.upload(files);
			toasts.ok(m.inbox_upload_queued({ count: queued }));
			await load();
		} catch (e) {
			toasts.error(m.inbox_upload_failed_toast({ error: errorMessage(e, m.inbox_upload_failed()) }));
		} finally {
			uploading -= files.length;
		}
	}

	const models = $derived(
		status
			? [
					{ name: m.inbox_model_vision(), role: m.inbox_model_vision_role(), up: status.model.vision },
					{ name: m.inbox_model_text(), role: m.inbox_model_text_role(), up: status.model.text },
				]
			: [],
	);
</script>

<svelte:head>
	<title>{m.inbox_page_title()}</title>
</svelte:head>

<div class="page narrow">
	<Heading level={1} size="lg">{m.inbox_heading()}</Heading>

	<Dropzone
		onfiles={upload}
		multiple
		label={uploading ? m.inbox_uploading({ count: uploading }) : m.inbox_drop_label()}
		hint={m.inbox_drop_hint()}
		disabled={uploading > 0}
	/>

	{#if error && !status}
		<EmptyState
			tone="danger"
			icon="alert-circle"
			title={m.inbox_load_error_title()}
			description={m.inbox_load_error_description({ error })}
			actionLabel={m.inbox_try_again()}
			onAction={load}
		/>
	{:else if !status}
		<AutoGrid min="8rem">
			{#each { length: 5 } as _, i (i)}<Skeleton height="4.5rem" />{/each}
		</AutoGrid>
	{:else}
		{#if error}
			<Callout tone="warn" title={m.inbox_stale_title()}>{error}</Callout>
		{/if}
		<AutoGrid min="8rem">
			<Metric label={m.inbox_metric_in_inbox()} value={status.inbox} size="sm" />
			<Metric label={m.inbox_metric_waiting()} value={status.jobs.pending} size="sm" />
			<Metric
				label={m.inbox_metric_running()}
				value={status.jobs.running}
				size="sm"
				tone={status.jobs.running ? 'info' : undefined}
			/>
			<Metric label={m.inbox_metric_done()} value={status.jobs.done} size="sm" />
			<Metric
				label={m.inbox_metric_failed()}
				value={status.jobs.failed}
				size="sm"
				tone={status.jobs.failed ? 'danger' : undefined}
				tintValue={status.jobs.failed > 0}
			/>
		</AutoGrid>

		<Stack gap="var(--sp-2)">
			<SectionHeader title={m.inbox_models_title()} level={2} size="sm" />
			<ul class="plain-list rows">
				{#each models as model (model.name)}
					<li>
						<div class="grow">
							<Text weight="medium">{model.name}</Text>
							<Text tone="muted" size="sm">{model.role}</Text>
						</div>
						<Badge
							tone={model.up ? 'ok' : 'danger'}
							icon={model.up ? 'check-circle' : 'x-circle'}
							size="sm"
						>
							{model.up ? m.inbox_model_reachable() : m.inbox_model_unreachable()}
						</Badge>
					</li>
				{/each}
			</ul>
			{#if models.some((model) => !model.up)}
				<Text as="p" tone="muted" size="sm">
					{m.inbox_models_unreachable_note()}
				</Text>
			{/if}
		</Stack>

		{#if duplicates && duplicates.pairs > 0}
			<Stack gap="var(--sp-2)">
				<SectionHeader title={m.inbox_duplicates_title()} level={2} size="sm" count={duplicates.pairs} />
				<ul class="plain-list rows">
					<li>
						<div class="grow">
							<Text weight="medium">
								{m.inbox_duplicates_summary({
									count: duplicates.pairs,
									documents: duplicates.documents,
								})}
							</Text>
							<Text tone="muted" size="sm">{m.inbox_duplicates_note()}</Text>
						</div>
						<Button size="sm" href={resolve('/duplicates')}>{m.inbox_duplicates_review()}</Button>
					</li>
				</ul>
			</Stack>
		{/if}

		<Stack gap="var(--sp-2)">
			<SectionHeader title={m.inbox_failed_title()} level={2} size="sm" count={status.failed.length || undefined} />
			{#if status.failed.length === 0}
				<Text as="p" tone="muted" size="sm">{m.inbox_failed_empty()}</Text>
			{:else}
				<ul class="plain-list rows">
					{#each status.failed as job (job.id)}
						<li class="job">
							<div class="grow">
								<Text weight="medium" wrap="anywhere">{job.payload.path ?? job.key.slice(0, 12)}</Text>
								<Text tone="danger" size="sm" wrap="anywhere">{job.error ?? m.inbox_failed_no_reason()}</Text>
								<Text tone="muted" size="sm">
									{m.inbox_failed_attempts({ count: job.attempts })}
									<Timestamp value={job.updated_at} mode="relative" size="sm" tone="muted" />
								</Text>
							</div>
						</li>
					{/each}
				</ul>
				<Text as="p" tone="muted" size="sm">
					{m.inbox_failed_retry_note()}
				</Text>
			{/if}
		</Stack>

		{#if mail && mail.processed.length > 0}
			<Stack gap="var(--sp-2)">
				<SectionHeader title={m.inbox_mail_title()} level={2} size="sm" />
				<Text as="p" tone="muted" size="sm">
					{mailNote[0]}<a href={resolve('/settings')}>{m.inbox_mail_note_settings_link()}</a
					>{mailNote[1]}
				</Text>
				{#if mail.processed.length > 0}
					<SectionHeader title={m.inbox_recent_mails_title()} level={3} size="sm" count={mail.processed.length} />
					<ul class="plain-list rows">
						{#each mail.processed as item (item.id)}
							<li>
								<div class="grow">
									<Text weight="medium" wrap="anywhere">{item.subject || m.inbox_mail_no_subject()}</Text>
									<Text tone="muted" size="sm" wrap="anywhere">
										{item.sender ?? m.inbox_mail_unknown_sender()} · {item.account}/{item.folder} ·
										<Timestamp value={item.processed_at} mode="relative" size="sm" tone="muted" />
									</Text>
									{#if item.error}
										<Text tone="danger" size="sm" wrap="anywhere">{item.error}</Text>
									{:else if item.detail}
										<Text tone="muted" size="sm" wrap="anywhere">{item.detail}</Text>
									{/if}
									{#if item.retry_at}
										<Text tone="muted" size="sm">
											{m.inbox_mail_next_try()} <Timestamp value={item.retry_at} mode="relative" size="sm" tone="muted" />
										</Text>
									{/if}
								</div>
								<Badge tone={mailTone[item.status]} size="sm">
									{item.status === 'ingested' && item.files !== 1
										? m.inbox_mail_files({ count: item.files })
										: mailLabel[item.status]}
								</Badge>
								{#if item.status !== 'ingested'}
									<Button size="sm" loading={retrying.includes(item.id)} onclick={() => retry(item)}>
										{m.inbox_mail_retry()}
									</Button>
								{/if}
							</li>
						{/each}
					</ul>
				{/if}
			</Stack>
		{/if}

		<Text tone="faint" size="xs">violet {status.version}</Text>
	{/if}
</div>

<style>
	.narrow {
		max-inline-size: 56rem;
	}
	.rows > li {
		display: flex;
		align-items: center;
		gap: var(--sp-3);
		padding-block: var(--sp-2);
	}
	.rows > li + li {
		border-block-start: 1px solid var(--border);
	}
	.grow {
		display: flex;
		flex-direction: column;
		flex: 1;
		min-inline-size: 0;
	}
</style>
