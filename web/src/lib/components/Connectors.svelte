<script lang="ts">
	import {
		Badge,
		Button,
		Checkbox,
		ConfirmModal,
		Field,
		Input,
		Modal,
		SectionHeader,
		Select,
		Stack,
		Text,
		Timestamp,
		toasts,
	} from '@dorsk/tsumikit';
	import {
		api,
		type Connector,
		type ConnectorInput,
		type ConnectorItem,
		type ConnectorKind,
		type ConnectorOption,
		type ConnectorsStatus,
		errorMessage,
	} from '#lib/api';
	import {
		AUTH_LABEL,
		FREQUENCIES,
		INTERVAL_UNITS,
		offsetText,
		optionDefaults,
		optionsOf,
		optionValues,
		runSummary,
		type ScheduleParts,
		scheduleOf,
		scheduleParts,
		scheduleText,
		WEEKDAYS,
	} from '#lib/connectors';
	import { parseNames } from '#lib/users';
	import { m } from '#lib/paraglide/messages.js';

	const POLL_MS = 5000;
	const uid = $props.id();

	let status = $state<ConnectorsStatus | null>(null);
	let failure = $state('');
	let kinds = $state<ConnectorKind[]>([]);
	let knownAreas = $state<string[]>([]);
	let starting = $state<string[]>([]);
	let connecting = $state<string[]>([]);
	let refetching = $state<number[]>([]);

	let codeOpen = $state(false);
	let codeFor = $state('');
	let prompt = $state('');
	let code = $state('');
	let codeBusy = $state(false);
	let codeFailure = $state('');

	const authTone = { ready: 'ok', needs_code: 'warn', needs_login: 'warn' } as const;
	const itemTone = { ingested: 'ok', skipped: undefined, failed: 'danger' } as const;
	const itemLabel = {
		ingested: m.connectors_item_fetched,
		skipped: m.connectors_item_skipped,
		failed: m.connectors_item_failed,
	};

	let formOpen = $state(false);
	let editing = $state<Connector | null>(null);
	let name = $state('');
	let kindName = $state('');
	let username = $state('');
	let password = $state('');
	let schedule = $state<ScheduleParts>(scheduleParts(''));
	let utcOffset = $state('');
	let area = $state('');
	let tags = $state('');
	let options = $state<Record<string, unknown>>({});
	let formBusy = $state(false);
	let formFailure = $state('');

	let removing = $state<Connector | null>(null);
	let removeOpen = $state(false);

	const kind = $derived(kinds.find((k) => k.kind === kindName));
	const kindChoices = $derived(kinds.map((k) => ({ value: k.kind, label: k.label })));
	const kindLabel = (kind: string) => kinds.find((k) => k.kind === kind)?.label ?? kind;
	const signsIn = (kind: string) => kinds.find((k) => k.kind === kind)?.signs_in ?? true;

	async function load() {
		try {
			status = await api.connectors();
			failure = '';
		} catch (e) {
			failure = errorMessage(e, m.connectors_load_failed());
		}
	}

	async function loadChoices() {
		try {
			kinds = (await api.connectorKinds()).kinds;
		} catch {
			kinds = [];
		}
		try {
			knownAreas = (await api.facets()).areas.map((f) => f.value);
		} catch {
			knownAreas = [];
		}
	}

	$effect(() => {
		loadChoices();
		load();
		const timer = setInterval(() => {
			if (document.visibilityState === 'visible' && !codeOpen && !formOpen) load();
		}, POLL_MS);
		return () => clearInterval(timer);
	});

	function openForm(connector: Connector | null) {
		editing = connector;
		name = connector?.name ?? '';
		kindName = connector?.kind ?? kinds[0]?.kind ?? '';
		const picked = kinds.find((k) => k.kind === kindName);
		username = connector?.username ?? '';
		password = '';
		schedule = scheduleParts(connector?.schedule ?? picked?.schedule ?? '');
		utcOffset = connector?.utc_offset ?? offsetText(new Date().getTimezoneOffset());
		area = connector?.area ?? '';
		tags = connector?.tags.join(', ') ?? '';
		options = optionValues(picked?.options ?? [], connector?.options);
		formFailure = '';
		formOpen = true;
	}

	function pickKind(name: string) {
		const picked = kinds.find((k) => k.kind === name);
		kindName = name;
		schedule = scheduleParts(picked?.schedule ?? '');
		options = optionDefaults(picked);
	}

	type Values = Record<string, unknown>;

	const textOf = (value: unknown) =>
		typeof value === 'string' || typeof value === 'number' ? String(value) : '';

	function chosen(values: Values, option: string): string[] {
		const value = values[option];
		return Array.isArray(value) ? value : [];
	}

	function toggle(values: Values, option: string, value: string, on: boolean) {
		const rest = chosen(values, option).filter((v) => v !== value);
		values[option] = on ? [...rest, value] : rest;
	}

	function entries(values: Values, option: string): Values[] {
		const value = values[option];
		return Array.isArray(value) ? value : [];
	}

	async function saveForm() {
		const input: ConnectorInput = {
			username: username.trim(),
			password: password || null,
			schedule: scheduleOf(schedule),
			utc_offset: utcOffset.trim(),
			area: area.trim() || null,
			tags: parseNames(tags),
			options: kind ? optionsOf(kind, options) : (editing?.options ?? {}),
		};
		formBusy = true;
		formFailure = '';
		try {
			if (editing) {
				const saved = await api.saveConnector(editing.name, input);
				toasts.ok(
					saved.auth === 'needs_login' && editing.auth !== 'needs_login'
						? m.connectors_saved_reconnect({ name: saved.name })
						: m.connectors_saved({ name: saved.name }),
				);
			} else {
				const added = await api.addConnector({ ...input, name: name.trim(), kind: kindName });
				toasts.ok(
					signsIn(added.kind)
						? m.connectors_added_connect({ name: added.name })
						: m.connectors_added_checking({ name: added.name }),
				);
			}
			formOpen = false;
			await load();
		} catch (e) {
			formFailure = errorMessage(e, m.connectors_save_failed());
		} finally {
			formBusy = false;
		}
	}

	async function remove() {
		if (!removing) return;
		const gone = removing.name;
		try {
			await api.removeConnector(gone);
			toasts.ok(m.connectors_removed({ name: gone }));
			await load();
		} catch (e) {
			toasts.error(errorMessage(e, m.connectors_remove_failed()));
		}
	}

	async function run(connector: Connector) {
		starting = [...starting, connector.name];
		try {
			await api.runConnector(connector.name);
			toasts.ok(m.connectors_run_started({ name: connector.name }));
			await load();
		} catch (e) {
			toasts.error(errorMessage(e, m.connectors_run_failed_to_start()));
		} finally {
			starting = starting.filter((name) => name !== connector.name);
		}
	}

	function askCode(name: string, sitePrompt: string | null) {
		codeFor = name;
		prompt = sitePrompt ?? '';
		code = '';
		codeFailure = '';
		codeOpen = true;
	}

	async function connect(connector: Connector) {
		connecting = [...connecting, connector.name];
		try {
			const answer = await api.connectConnector(connector.name);
			if (answer.auth === 'needs_code') askCode(connector.name, answer.prompt);
			else toasts.ok(m.connectors_signed_in({ name: connector.name }));
			await load();
		} catch (e) {
			toasts.error(errorMessage(e, m.connectors_sign_in_failed()));
		} finally {
			connecting = connecting.filter((name) => name !== connector.name);
		}
	}

	async function submitCode() {
		const entered = code.trim();
		if (!entered) {
			codeFailure = m.connectors_code_missing();
			return;
		}
		codeBusy = true;
		codeFailure = '';
		try {
			await api.submitConnectorCode(codeFor, entered);
			codeOpen = false;
			toasts.ok(m.connectors_code_accepted({ name: codeFor }));
			await load();
		} catch (e) {
			codeFailure = errorMessage(e, m.connectors_code_rejected());
		} finally {
			codeBusy = false;
		}
	}

	async function refetch(item: ConnectorItem) {
		refetching = [...refetching, item.id];
		try {
			await api.refetchConnectorItem(item.id);
			toasts.ok(m.connectors_refetch_started({ name: item.connector }));
			await load();
		} catch (e) {
			toasts.error(errorMessage(e, m.connectors_refetch_failed()));
		} finally {
			refetching = refetching.filter((id) => id !== item.id);
		}
	}
</script>

<Stack gap="var(--sp-2)">
	<SectionHeader
		title={m.connectors_title()}
		level={2}
		size="sm"
		count={status?.connectors.length || undefined}
	>
		{#snippet actions()}
			<Button size="sm" disabled={kinds.length === 0} onclick={() => openForm(null)}>
				{m.connectors_add()}
			</Button>
		{/snippet}
	</SectionHeader>
	<Text as="p" tone="muted" size="sm">
		{m.connectors_intro()}
	</Text>
	{#if failure && !status}
		<Text as="p" tone="danger" size="sm" role="alert">{failure}</Text>
	{:else if status}
		{#if status.connectors.length > 0}
			<ul class="plain-list rows">
				{#each status.connectors as connector (connector.name)}
					<li>
						<div class="grow">
							<div class="line">
								<Text weight="medium" wrap="anywhere">{connector.name}</Text>
								<Badge size="xs" tone="muted">{kindLabel(connector.kind)}</Badge>
								{#if signsIn(connector.kind)}
									<Badge size="xs" tone={authTone[connector.auth]}>{AUTH_LABEL[connector.auth]}</Badge>
								{/if}
							</div>
							<Text tone="muted" size="sm" wrap="anywhere">
								{connector.username} · {scheduleText(connector.schedule, connector.utc_offset)}
							</Text>
							<Text tone="muted" size="sm">
								{#if connector.running}
									{m.connectors_checking_now()}
								{:else if connector.next_run}
									{m.connectors_next_run()} <Timestamp value={connector.next_run} mode="relative" size="sm" tone="muted" />
								{:else}
									{m.connectors_no_run_until_signed_in()}
								{/if}
								·
								{#if connector.last_run}
									{m.connectors_last_run()} <Timestamp value={connector.last_run} mode="relative" size="sm" tone="muted" />
								{:else}
									{m.connectors_never_ran()}
								{/if}
							</Text>
							<Text tone="muted" size="sm">{runSummary(connector)}</Text>
							{#if connector.auth === 'needs_code' && connector.prompt}
								<Text tone="warn" size="sm" wrap="anywhere">{connector.prompt}</Text>
							{:else if connector.last_error}
								<Text tone="danger" size="sm" wrap="anywhere">{connector.last_error}</Text>
							{/if}
						</div>
						<div class="buttons">
							{#if connector.auth === 'needs_code'}
								<Button
									size="sm"
									onclick={() => askCode(connector.name, connector.prompt)}
								>
									{m.connectors_enter_code()}
								</Button>
							{/if}
							{#if connector.auth !== 'ready'}
								<Button
									size="sm"
									loading={connecting.includes(connector.name)}
									onclick={() => connect(connector)}
								>
									{connector.auth === 'needs_code' ? m.connectors_send_new_code() : m.connectors_connect()}
								</Button>
							{/if}
							<Button
								size="sm"
								disabled={connector.auth === 'needs_code'}
								loading={connector.running || starting.includes(connector.name)}
								onclick={() => run(connector)}
							>
								{m.connectors_run_now()}
							</Button>
							<Button
								size="sm"
								variant="ghost"
								aria-label={m.connectors_edit_named({ name: connector.name })}
								onclick={() => openForm(connector)}
							>
								{m.common_edit()}
							</Button>
							<Button
								size="sm"
								variant="ghost"
								aria-label={m.connectors_remove_named({ name: connector.name })}
								onclick={() => {
									removing = connector;
									removeOpen = true;
								}}
							>
								{m.common_remove()}
							</Button>
						</div>
					</li>
				{/each}
			</ul>
		{:else}
			<Text as="p" tone="muted" size="sm">{m.connectors_none()}</Text>
		{/if}

		{#if status.items.length > 0}
			<SectionHeader title={m.connectors_recent_documents()} level={3} size="sm" count={status.items.length} />
			<ul class="plain-list rows">
				{#each status.items as item (item.id)}
					<li>
						<div class="grow">
							<Text weight="medium" wrap="anywhere">{item.title || item.remote_id}</Text>
							<Text tone="muted" size="sm" wrap="anywhere">
								{item.connector}{item.date ? ` · ${item.date}` : ''} ·
								<Timestamp value={item.fetched_at} mode="relative" size="sm" tone="muted" />
							</Text>
							{#if item.error}
								<Text tone="danger" size="sm" wrap="anywhere">{item.error}</Text>
							{:else if item.detail}
								<Text tone="muted" size="sm" wrap="anywhere">{item.detail}</Text>
							{/if}
						</div>
						<div class="buttons">
							<Badge tone={itemTone[item.status]} size="sm">{itemLabel[item.status]()}</Badge>
							<Button
								size="sm"
								loading={refetching.includes(item.id)}
								aria-label={m.connectors_fetch_again_named({ name: item.title || item.remote_id })}
								onclick={() => refetch(item)}
							>
								{m.connectors_fetch_again()}
							</Button>
						</div>
					</li>
				{/each}
			</ul>
		{/if}
	{/if}
</Stack>

{#snippet fields(specs: ConnectorOption[], values: Values, path: string)}
	{#each specs as option (option.name)}
		{@const id = `${uid}-option-${path}${option.name}`}
		{@const hint = option.help ?? undefined}
		{#if option.type === 'choices'}
			<Field label={option.label} {hint}>
				<div class="choices" role="group" aria-label={option.label}>
					{#each option.choices as choice (choice.value)}
						<Checkbox
							label={choice.label}
							checked={chosen(values, option.name).includes(choice.value)}
							onchange={(e) => toggle(values, option.name, choice.value, e.currentTarget.checked)}
						/>
					{/each}
				</div>
			</Field>
		{:else if option.type === 'choice'}
			<Field label={option.label} for={id} {hint}>
				<Select
					{id}
					value={textOf(values[option.name])}
					options={option.choices}
					onchange={(e) => (values[option.name] = e.currentTarget.value)}
				/>
			</Field>
		{:else if option.type === 'boolean'}
			<div class="group">
				<Checkbox
					label={option.label}
					checked={values[option.name] === true}
					onchange={(e) => (values[option.name] = e.currentTarget.checked)}
				/>
				{#if option.help}
					<Text as="p" tone="muted" size="sm">{option.help}</Text>
				{/if}
			</div>
		{:else if option.type === 'group'}
			{@const item = option.item.toLowerCase()}
			<div class="group" role="group" aria-label={option.label}>
				<Text weight="medium" size="sm">{option.label}</Text>
				{#if option.help}
					<Text as="p" tone="muted" size="sm">{option.help}</Text>
				{/if}
				{#each entries(values, option.name) as entry, at}
					<div class="entry" role="group" aria-label="{option.item} {at + 1}">
						<div class="line between">
							<Text weight="medium" size="sm">{option.item} {at + 1}</Text>
							<Button
								size="sm"
								variant="ghost"
								disabled={entries(values, option.name).length <= option.min}
								aria-label={m.connectors_remove_entry({ item, number: at + 1 })}
								onclick={() => entries(values, option.name).splice(at, 1)}
							>
								{m.common_remove()}
							</Button>
						</div>
						<div class="entry-fields">
							{@render fields(option.fields, entry, `${path}${option.name}-${at}-`)}
						</div>
					</div>
				{/each}
				<div>
					<Button
						size="sm"
						onclick={() => entries(values, option.name).push(optionValues(option.fields))}
					>
						{m.connectors_add_entry({ item })}
					</Button>
				</div>
			</div>
		{:else}
			<Field
				label={option.label}
				for={id}
				hint={option.type === 'text_list' ? [option.help, m.common_separated_by_commas()].filter(Boolean).join(' ') : hint}
			>
				<Input
					{id}
					type={option.type === 'text_list' ? 'text' : option.type}
					value={textOf(values[option.name])}
					min={option.type === 'number' ? (option.min ?? undefined) : undefined}
					max={option.type === 'number' ? (option.max ?? undefined) : undefined}
					inputmode={option.type === 'number' ? 'numeric' : undefined}
					placeholder={option.type === 'text' ? (option.placeholder ?? undefined) : undefined}
					required={option.type === 'text' && option.required}
					autocomplete="off"
					oninput={(e) => (values[option.name] = e.currentTarget.value)}
				/>
			</Field>
		{/if}
	{/each}
{/snippet}

<Modal
	bind:open={formOpen}
	title={editing ? m.connectors_edit_named({ name: editing.name }) : m.connectors_add()}
	busy={formBusy}
>
	{#snippet body()}
		<Stack gap="var(--sp-3)">
			{#if !editing}
				<Field
					label={m.connectors_name()}
					for="{uid}-name"
					hint={m.connectors_name_hint()}
				>
					<Input id="{uid}-name" bind:value={name} placeholder={m.connectors_name_placeholder()} autocomplete="off" />
				</Field>
				<Field label={m.connectors_kind()} for="{uid}-kind">
					<Select
						id="{uid}-kind"
						value={kindName}
						options={kindChoices}
						onchange={(e) => pickKind(e.currentTarget.value)}
					/>
				</Field>
			{/if}
			<Field
				label={m.connectors_username()}
				for="{uid}-username"
				hint={kind?.signs_in === false
					? m.connectors_username_hint_mailbox()
					: m.connectors_username_hint_site()}
			>
				<Input id="{uid}-username" bind:value={username} autocomplete="off" />
			</Field>
			<Field
				label={m.connectors_password()}
				for="{uid}-password"
				hint={editing
					? m.connectors_password_hint_set()
					: m.connectors_password_hint_new()}
			>
				<Input
					id="{uid}-password"
					type="password"
					bind:value={password}
					placeholder={editing ? m.connectors_password_unchanged() : ''}
					autocomplete="new-password"
				/>
			</Field>
			{#if editing && kind?.signs_in !== false}
				<Text as="p" tone="muted" size="sm">
					{m.connectors_credentials_change_note()}
				</Text>
			{/if}

			<Field label={m.connectors_runs()} for="{uid}-every">
				<Select id="{uid}-every" bind:value={schedule.every} options={FREQUENCIES} />
			</Field>
			<div class="pair">
				{#if schedule.every === 'interval'}
					<Field label={m.connectors_every()} for="{uid}-count">
						<Input
							id="{uid}-count"
							type="number"
							min="1"
							inputmode="numeric"
							bind:value={schedule.count}
						/>
					</Field>
					<Field label={m.connectors_unit()} for="{uid}-unit">
						<Select id="{uid}-unit" bind:value={schedule.unit} options={INTERVAL_UNITS} />
					</Field>
				{:else}
					{#if schedule.every === 'weekly'}
						<Field label={m.connectors_day()} for="{uid}-weekday">
							<Select id="{uid}-weekday" bind:value={schedule.weekday} options={WEEKDAYS} />
						</Field>
					{:else if schedule.every === 'monthly'}
						<Field label={m.connectors_day_of_month()} for="{uid}-month-day" hint={m.connectors_day_of_month_hint()}>
							<Input
								id="{uid}-month-day"
								type="number"
								min="1"
								max="28"
								inputmode="numeric"
								bind:value={schedule.monthDay}
							/>
						</Field>
					{/if}
					<Field label={m.connectors_at()} for="{uid}-at">
						<Input id="{uid}-at" type="time" bind:value={schedule.at} />
					</Field>
					<Field label={m.connectors_utc_offset()} for="{uid}-offset" hint={m.connectors_utc_offset_hint()}>
						<Input id="{uid}-offset" bind:value={utcOffset} mono autocomplete="off" />
					</Field>
				{/if}
			</div>

			{@render fields(kind?.options ?? [], options, '')}

			<Field
				label={m.connectors_area()}
				for="{uid}-area"
				hint={m.connectors_area_hint()}
			>
				<Input id="{uid}-area" bind:value={area} list="{uid}-areas" autocomplete="off" />
			</Field>
			<datalist id="{uid}-areas">
				{#each knownAreas as known (known)}<option value={known}></option>{/each}
			</datalist>
			<Field label={m.connectors_tags()} for="{uid}-tags" hint={m.connectors_tags_hint()}>
				<Input id="{uid}-tags" bind:value={tags} autocomplete="off" />
			</Field>
			{#if formFailure}
				<Text as="p" tone="danger" size="sm" role="alert">{formFailure}</Text>
			{/if}
		</Stack>
	{/snippet}
	{#snippet footer()}
		<Button onclick={() => (formOpen = false)} disabled={formBusy}>{m.common_cancel()}</Button>
		<Button variant="primary" loading={formBusy} onclick={saveForm}>
			{editing ? m.common_save() : m.connectors_add()}
		</Button>
	{/snippet}
</Modal>

<ConfirmModal
	bind:open={removeOpen}
	title={m.connectors_remove_title()}
	message={removing
		? m.connectors_remove_message({ name: removing.name })
		: ''}
	confirmLabel={m.common_remove()}
	tone="danger"
	onconfirm={remove}
/>

<Modal bind:open={codeOpen} title={m.connectors_code_title({ name: codeFor })} busy={codeBusy}>
	{#snippet body()}
		<Stack gap="var(--sp-3)">
			<Text as="p" tone="muted" size="sm">
				{prompt || m.connectors_code_prompt_default()}
			</Text>
			<Text as="p" tone="muted" size="sm">{m.connectors_code_validity()}</Text>
			<Field label={m.connectors_code()} for="{uid}-code">
				<Input
					id="{uid}-code"
					bind:value={code}
					mono
					inputmode="numeric"
					autocomplete="one-time-code"
					maxlength={64}
					invalid={codeFailure !== ''}
					onenter={submitCode}
				/>
			</Field>
			{#if codeFailure}
				<Text as="p" tone="danger" size="sm" role="alert">{codeFailure}</Text>
			{/if}
		</Stack>
	{/snippet}
	{#snippet footer()}
		<Button onclick={() => (codeOpen = false)} disabled={codeBusy}>{m.common_cancel()}</Button>
		<Button variant="primary" loading={codeBusy} onclick={submitCode}>{m.connectors_sign_in()}</Button>
	{/snippet}
</Modal>

<style>
	.rows > li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--sp-2) var(--sp-3);
		padding-block: var(--sp-3);
	}
	.rows > li + li {
		border-block-start: 1px solid var(--border);
	}
	.grow {
		display: flex;
		flex-direction: column;
		flex: 1 1 16rem;
		min-inline-size: 0;
	}
	.pair {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(9rem, 1fr));
		gap: var(--sp-3);
	}
	.group,
	.entry {
		display: flex;
		flex-direction: column;
		gap: var(--sp-2);
	}
	.entry {
		padding: var(--sp-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
	}
	.entry-fields {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
		gap: var(--sp-3);
		align-items: start;
	}
	.between {
		justify-content: space-between;
	}
	.choices {
		display: flex;
		flex-wrap: wrap;
		gap: var(--sp-2) var(--sp-4);
	}
	.line,
	.buttons {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--sp-2);
	}
</style>
