<script lang="ts">
	import {
		Badge,
		Button,
		Callout,
		ConfirmModal,
		EmptyState,
		Field,
		Heading,
		IconButton,
		Input,
		Modal,
		SectionHeader,
		Skeleton,
		Stack,
		Text,
		Timestamp,
		toasts,
	} from '@dorsk/tsumikit';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { api, errorMessage, type Passkey, type Session } from '#lib/api';
	import { hasSession, loginHref, passwordProblem } from '#lib/auth';
	import { session, signedInAs } from '#lib/session.svelte.ts';
	import { addPasskey as createAndAdd } from '#lib/passkeys';
	import { m } from '#lib/paraglide/messages.js';
	import { passkeyError, passkeysSupported } from '@dorsk/kagi';

	const uid = $props.id();
	const inApp = window.genkan !== undefined;
	const canPasskey = !inApp && passkeysSupported();

	const me = $derived(session.me);

	let passkeys = $state<Passkey[] | null>(null);
	let sessions = $state<Session[] | null>(null);
	let error = $state('');

	let current = $state('');
	let password = $state('');
	let confirm = $state('');
	let passwordBusy = $state(false);
	let passwordFailure = $state('');

	let keyName = $state('');
	let keyBusy = $state(false);
	let keyFailure = $state('');

	let renaming = $state<Passkey | null>(null);
	let renameOpen = $state(false);
	let renameTo = $state('');
	let renameBusy = $state(false);
	let renameFailure = $state('');

	let removing = $state<Passkey | null>(null);
	let removeOpen = $state(false);

	let ending = $state<Session | null>(null);
	let endOpen = $state(false);

	async function load() {
		error = '';
		try {
			const who = await api.me();
			signedInAs(who);
			if (!hasSession(who)) return;
			const [k, s] = await Promise.all([api.passkeys(), api.sessions()]);
			passkeys = k;
			sessions = s;
		} catch (e) {
			error = errorMessage(e, m.account_load_failed());
		}
	}

	async function refreshMe() {
		signedInAs(await api.me());
	}

	load();

	async function changePassword(event: SubmitEvent) {
		event.preventDefault();
		if (!me?.name) return;
		if (me.password && !current) {
			passwordFailure = m.account_current_password_missing();
			return;
		}
		const problem = passwordProblem(password, me.name, confirm);
		if (problem) {
			passwordFailure = problem;
			return;
		}
		passwordBusy = true;
		passwordFailure = '';
		try {
			await api.changePassword(password, me.password ? current : undefined);
			current = password = confirm = '';
			await refreshMe();
			await load();
			toasts.ok(m.account_password_changed());
		} catch (e) {
			passwordFailure = errorMessage(e, m.account_password_change_failed());
		} finally {
			passwordBusy = false;
		}
	}

	async function addPasskey(event: SubmitEvent) {
		event.preventDefault();
		keyBusy = true;
		keyFailure = '';
		try {
			const added = await createAndAdd(keyName.trim() || undefined);
			keyName = '';
			await refreshMe();
			await load();
			toasts.ok(m.account_passkey_added_toast({ name: added.name }));
		} catch (e) {
			keyFailure = passkeyError(e, m.account_passkey_add_failed());
		} finally {
			keyBusy = false;
		}
	}

	function openRename(key: Passkey) {
		renaming = key;
		renameTo = key.name;
		renameFailure = '';
		renameOpen = true;
	}

	async function rename() {
		if (!renaming) return;
		const to = renameTo.trim();
		if (!to) {
			renameFailure = m.account_passkey_name_missing();
			return;
		}
		renameBusy = true;
		renameFailure = '';
		try {
			if (to !== renaming.name) await api.renamePasskey(renaming.name, to);
			renameOpen = false;
			await refreshMe();
			await load();
		} catch (e) {
			renameFailure = errorMessage(e, m.account_passkey_rename_failed());
		} finally {
			renameBusy = false;
		}
	}

	async function removePasskey() {
		if (!removing) return;
		const name = removing.name;
		try {
			await api.removePasskey(name);
			await refreshMe();
			await load();
			toasts.ok(m.account_passkey_removed_toast({ name }));
		} catch (e) {
			toasts.error(errorMessage(e, m.account_passkey_remove_failed()));
		}
	}

	async function endSession() {
		if (!ending) return;
		const target = ending;
		try {
			await api.endSession(target.id);
			if (target.current) {
				signedInAs(null);
				await goto(resolve('/login'));
				return;
			}
			await load();
		} catch (e) {
			toasts.error(errorMessage(e, m.account_session_end_failed()));
		}
	}
</script>

<svelte:head>
	<title>{m.account_page_title()}</title>
</svelte:head>

<div class="page narrow">
	<Heading level={1} size="lg">{me?.name ? m.account_heading_named({ name: me.name }) : m.account_heading()}</Heading>

	{#if error && !passkeys}
		<EmptyState
			tone="danger"
			icon="alert-circle"
			title={m.account_load_error_title()}
			description={error}
			actionLabel={m.account_try_again()}
			onAction={load}
		/>
	{:else if !me}
		<Skeleton lines={6} />
	{:else if !hasSession(me)}
		<Callout tone="info" title={m.account_sign_in_first_title()}>
			{m.account_sign_in_first_body()}
			{#snippet actions()}
				<Button size="sm" variant="primary" href={loginHref('/account')}>{m.account_sign_in()}</Button>
			{/snippet}
		</Callout>
	{:else if !passkeys || !sessions}
		<Skeleton lines={8} />
	{:else}
		<Stack gap="var(--sp-2)">
			<SectionHeader title={m.account_passkeys_title()} level={2} size="sm" count={passkeys.length || undefined} />
			{#if passkeys.length === 0}
				<Text as="p" tone="muted" size="sm">
					{m.account_passkeys_empty()}
				</Text>
			{:else}
				<ul class="plain-list rows">
					{#each passkeys as key (key.name)}
						<li class="row">
							<div class="grow">
								<Text weight="medium" wrap="anywhere">{key.name}</Text>
								<Text size="sm" tone="muted">
									{m.account_passkey_added_at()} <Timestamp value={key.created} mode="relative" size="sm" tone="muted" />
								</Text>
							</div>
							<Button size="sm" onclick={() => openRename(key)}>{m.account_rename()}</Button>
							<IconButton
								icon="trash"
								label={m.account_passkey_remove_label({ name: key.name })}
								variant="ghost"
								box="sm"
								hoverDanger
								onclick={() => {
									removing = key;
									removeOpen = true;
								}}
							/>
						</li>
					{/each}
				</ul>
			{/if}
			{#if canPasskey}
				<form class="add" onsubmit={addPasskey} novalidate>
					<Field
						label={m.account_passkey_name_label()}
						for="{uid}-key"
						hint={m.account_passkey_name_hint()}
						grow
					>
						<Input id="{uid}-key" bind:value={keyName} placeholder={m.account_passkey_name_placeholder()} autocomplete="off" />
					</Field>
					<Button type="submit" variant="primary" loading={keyBusy}>{m.account_passkey_add()}</Button>
				</form>
				{#if keyFailure}
					<Text as="p" tone="danger" size="sm" role="alert">{keyFailure}</Text>
				{/if}
			{:else}
				<Text as="p" tone="muted" size="sm">{inApp ? m.account_passkeys_in_browser() : m.account_passkeys_unsupported()}</Text>
			{/if}
		</Stack>

		<Stack gap="var(--sp-2)">
			<SectionHeader title={m.account_password_title()} level={2} size="sm" />
			<form class="form" onsubmit={changePassword} novalidate>
				{#if me.password}
					<Field label={m.account_current_password()} for="{uid}-current">
						<Input
							id="{uid}-current"
							type="password"
							bind:value={current}
							autocomplete="current-password"
						/>
					</Field>
				{:else}
					<Text as="p" tone="muted" size="sm">{m.account_password_not_needed()}</Text>
				{/if}
				<Field label={m.account_new_password()} for="{uid}-new" hint={m.account_new_password_hint()}>
					<Input id="{uid}-new" type="password" bind:value={password} autocomplete="new-password" />
				</Field>
				<Field label={m.account_new_password_again()} for="{uid}-confirm">
					<Input
						id="{uid}-confirm"
						type="password"
						bind:value={confirm}
						autocomplete="new-password"
					/>
				</Field>
				{#if passwordFailure}
					<Text as="p" tone="danger" size="sm" role="alert">{passwordFailure}</Text>
				{/if}
				<div>
					<Button type="submit" size="sm" loading={passwordBusy}>
						{me.password ? m.account_change_password() : m.account_set_password()}
					</Button>
				</div>
			</form>
		</Stack>

		<Stack gap="var(--sp-2)">
			<SectionHeader title={m.account_sessions_title()} level={2} size="sm" count={sessions.length || undefined} />
			<Text as="p" tone="muted" size="sm">
				{m.account_sessions_description()}
			</Text>
			<ul class="plain-list rows">
				{#each sessions as s (s.id)}
					<li class="row">
						<div class="grow">
							<div class="line">
								<Text weight="medium" wrap="anywhere">{s.label || m.account_session_unknown_browser()}</Text>
								{#if s.current}<Badge size="xs" tone="violet">{m.account_session_this_browser()}</Badge>{/if}
								<Badge size="xs" tone="muted">{s.credential}</Badge>
							</div>
							<div class="line">
								<Text size="sm" tone="muted">
									{m.account_session_signed_in_at()} <Timestamp value={s.created} mode="relative" size="sm" tone="muted" />
								</Text>
								<Text size="sm" tone="muted">
									{m.account_session_last_used_at()} <Timestamp value={s.last_seen} mode="relative" size="sm" tone="muted" />
								</Text>
							</div>
						</div>
						<Button
							size="sm"
							variant={s.current ? 'default' : 'danger'}
							onclick={() => {
								ending = s;
								endOpen = true;
							}}
						>
							{s.current ? m.account_sign_out() : m.account_session_end()}
						</Button>
					</li>
				{/each}
			</ul>
		</Stack>
	{/if}
</div>

<Modal bind:open={renameOpen} title={m.account_rename_title()} busy={renameBusy}>
	{#snippet body()}
		<Stack gap="var(--sp-3)">
			<Field label={m.account_passkey_name_label()} for="{uid}-rename">
				<Input id="{uid}-rename" bind:value={renameTo} autocomplete="off" onenter={rename} />
			</Field>
			{#if renameFailure}
				<Text as="p" tone="danger" size="sm" role="alert">{renameFailure}</Text>
			{/if}
		</Stack>
	{/snippet}
	{#snippet footer()}
		<Button onclick={() => (renameOpen = false)} disabled={renameBusy}>{m.account_cancel()}</Button>
		<Button variant="primary" loading={renameBusy} onclick={rename}>{m.account_rename()}</Button>
	{/snippet}
</Modal>

<ConfirmModal
	bind:open={removeOpen}
	title={m.account_remove_title()}
	message={removing ? m.account_remove_message({ name: removing.name }) : ''}
	confirmLabel={m.account_remove()}
	tone="danger"
	onconfirm={removePasskey}
/>

<ConfirmModal
	bind:open={endOpen}
	title={ending?.current ? m.account_sign_out_title() : m.account_end_session_title()}
	message={ending
		? m.account_end_session_message({ browser: ending.label || m.account_session_that_browser() })
		: ''}
	confirmLabel={ending?.current ? m.account_sign_out() : m.account_end_session()}
	tone="danger"
	onconfirm={endSession}
/>

<style>
	.narrow {
		max-inline-size: 48rem;
	}
	.form {
		display: flex;
		flex-direction: column;
		gap: var(--sp-3);
		max-inline-size: 24rem;
	}
	.add {
		display: flex;
		align-items: flex-end;
		gap: var(--sp-2);
		max-inline-size: 32rem;
	}
	.rows > li + li {
		border-block-start: 1px solid var(--border);
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--sp-3);
		padding-block: var(--sp-3);
	}
	.line {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--sp-2);
	}
	.grow {
		display: flex;
		flex-direction: column;
		flex: 1;
		min-inline-size: 0;
	}
</style>
