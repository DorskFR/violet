<script lang="ts">
	import {
		Badge,
		Button,
		Callout,
		Checkbox,
		ConfirmModal,
		CopyButton,
		EmptyState,
		Field,
		Heading,
		IconButton,
		Input,
		Link,
		Modal,
		SectionHeader,
		Select,
		Skeleton,
		Stack,
		Text,
		Timestamp,
		toasts,
	} from '@dorsk/tsumikit';
	import { resolve } from '$app/paths';
	import {
		api,
		errorMessage,
		type Role,
		type Scope,
		type User,
		type Users,
	} from '#lib/api';
	import { passwordProblem } from '#lib/auth';
	import Connectors from '#lib/components/Connectors.svelte';
	import ScannerHosts from '#lib/components/ScannerHosts.svelte';
	import { m } from '#lib/paraglide/messages.js';
	import { session } from '#lib/session.svelte.ts';
	import { announce } from '#lib/undo';
	import { expiryFromDate, inviteLink, isAdmin, isExpired } from '#lib/users';

	const uid = $props.id();

	const ROLES = [
		{ value: 'member', label: m.settings_role_member() },
		{ value: 'admin', label: m.settings_role_admin() },
	];
	const SCOPES = [
		{ value: 'read', label: m.settings_scope_read() },
		{ value: 'write', label: m.settings_scope_write() },
		{ value: 'admin', label: m.settings_scope_admin() },
	];

	let users = $state<Users | null>(null);
	let error = $state('');

	let userOpen = $state(false);
	let editing = $state<User | null>(null);
	let userName = $state('');
	let userRole = $state<Role>('member');
	let userPassword = $state('');
	let userConfirm = $state('');
	let userWithPassword = $state(false);
	let userBusy = $state(false);
	const canInvite = $derived(session.login?.mode !== 'off');
	const asksPassword = $derived(!editing && (userWithPassword || !canInvite));

	let inviting = $state<string | null>(null);
	let inviteOpen = $state(false);
	let link = $state('');
	let userFailure = $state('');
	let userKeepsLibrary = $state(false);
	const leftLibrary = $derived(
		!editing && !!users?.left_libraries.includes(userName.trim().toLowerCase()),
	);

	let resetting = $state<User | null>(null);
	let resetOpen = $state(false);
	let resetPassword = $state('');
	let resetConfirm = $state('');
	let resetBusy = $state(false);
	let resetFailure = $state('');

	let removing = $state<User | null>(null);
	let removeOpen = $state(false);

	let tokenOpen = $state(false);
	let tokenUser = $state<User | null>(null);
	let tokenName = $state('');
	let tokenScope = $state<Scope>('write');
	let tokenExpiry = $state('');
	let tokenBusy = $state(false);
	let tokenFailure = $state('');
	let secret = $state('');

	let revoking = $state<{ user: string; token: string } | null>(null);
	let revokeOpen = $state(false);


	const undoable = {
		undo: (entry: string) => api.undo(entry),
		show: (message: string, options: Parameters<typeof toasts.show>[1]) =>
			toasts.show(message, options),
	};

	async function load() {
		error = '';
		try {
			users = await api.users();
		} catch (e) {
			error = errorMessage(e, m.settings_load_failed());
		}
	}

	const admin = $derived(isAdmin(session.me));

	$effect(() => {
		if (admin) load();
	});

	function done(message: string, entry: string) {
		announce(undoable, message, entry, load);
	}

	function openUser(user: User | null) {
		editing = user;
		userName = user?.name ?? '';
		userRole = user?.role ?? 'member';
		userPassword = '';
		userConfirm = '';
		userKeepsLibrary = false;
		userWithPassword = false;
		userFailure = '';
		userOpen = true;
	}

	async function saveUser() {
		const name = userName.trim();
		if (!editing && !name) {
			userFailure = m.settings_user_name_missing();
			return;
		}
		if (leftLibrary && !userKeepsLibrary) {
			userFailure = m.settings_left_library_unconfirmed({ name });
			return;
		}
		if (asksPassword) {
			const problem = passwordProblem(userPassword, name, userConfirm);
			if (problem) {
				userFailure = problem;
				return;
			}
		}
		userBusy = true;
		userFailure = '';
		try {
			const { entry } = editing
				? await api.updateUser(editing.name, { role: userRole })
				: await api.addUser({
						name,
						role: userRole,
						...(asksPassword ? { password: userPassword } : {}),
						...(leftLibrary ? { keep_library: true } : {}),
					});
			const invites = !editing && !asksPassword;
			userOpen = false;
			done(
				editing
					? m.settings_user_updated({ name: editing.name })
					: m.settings_user_added({ name }),
				entry,
			);
			await load();
			if (invites) await invite(name);
		} catch (e) {
			userFailure = errorMessage(e, m.settings_user_save_failed());
		} finally {
			userBusy = false;
		}
	}

	async function invite(name: string) {
		try {
			const made = await api.inviteUser(name);
			inviting = name;
			link = inviteLink(location.origin, made.token);
			inviteOpen = true;
			await load();
		} catch (e) {
			toasts.error(errorMessage(e, m.settings_invite_failed({ name })));
		}
	}

	function closeInvite() {
		inviteOpen = false;
		link = '';
	}

	function openReset(user: User) {
		resetting = user;
		resetPassword = '';
		resetConfirm = '';
		resetFailure = '';
		resetOpen = true;
	}

	async function saveReset() {
		if (!resetting) return;
		const problem = passwordProblem(resetPassword, resetting.name, resetConfirm);
		if (problem) {
			resetFailure = problem;
			return;
		}
		resetBusy = true;
		resetFailure = '';
		try {
			const { entry } = await api.resetPassword(resetting.name, resetPassword);
			resetOpen = false;
			done(m.settings_password_set({ name: resetting.name }), entry);
			await load();
		} catch (e) {
			resetFailure = errorMessage(e, m.settings_password_set_failed());
		} finally {
			resetBusy = false;
		}
	}

	async function removeUser() {
		if (!removing) return;
		const name = removing.name;
		try {
			const { entry } = await api.removeUser(name);
			done(m.settings_user_removed({ name }), entry);
			await load();
		} catch (e) {
			toasts.error(errorMessage(e, m.settings_user_remove_failed()));
		}
	}

	function openToken(user: User) {
		tokenUser = user;
		tokenName = '';
		tokenScope = 'write';
		tokenExpiry = '';
		tokenFailure = '';
		secret = '';
		tokenOpen = true;
	}

	function closeToken() {
		tokenOpen = false;
		secret = '';
	}

	async function addToken() {
		if (!tokenUser) return;
		const name = tokenName.trim();
		if (!name) {
			tokenFailure = m.settings_token_name_missing();
			return;
		}
		const expires = expiryFromDate(tokenExpiry);
		if (tokenExpiry && !expires) {
			tokenFailure = m.settings_token_expiry_invalid();
			return;
		}
		tokenBusy = true;
		tokenFailure = '';
		try {
			const created = await api.addToken(tokenUser.name, { name, scope: tokenScope, expires });
			secret = created.token;
			done(m.settings_token_added({ name, user: tokenUser.name }), created.entry);
			await load();
		} catch (e) {
			tokenFailure = errorMessage(e, m.settings_token_create_failed());
		} finally {
			tokenBusy = false;
		}
	}

	async function revokeToken() {
		if (!revoking) return;
		const { user, token } = revoking;
		try {
			const { entry } = await api.revokeToken(user, token);
			done(m.settings_token_revoked({ name: token }), entry);
			await load();
		} catch (e) {
			toasts.error(errorMessage(e, m.settings_token_revoke_failed()));
		}
	}

	function passkeyCount(n: number): string {
		return n === 0 ? m.settings_no_passkey() : m.settings_passkey_count({ count: n });
	}

	const journalNote = m.settings_journal_note({ activity: '\u0000' }).split('\u0000');
</script>

<svelte:head>
	<title>{m.settings_page_title()}</title>
</svelte:head>

<div class="page narrow">
	<Heading level={1} size="lg">{m.settings_heading()}</Heading>

	{#if !session.me}
		<Skeleton lines={8} />
	{:else if !admin}
		<Connectors />
	{:else if error && !users}
		<EmptyState
			tone="danger"
			icon="alert-circle"
			title={m.settings_load_error_title()}
			description={error}
			actionLabel={m.settings_try_again()}
			onAction={load}
		/>
	{:else if !users}
		<Skeleton lines={8} />
	{:else}
		<Stack gap="var(--sp-2)">
			<SectionHeader title={m.settings_users_title()} level={2} size="sm" count={users.users.length || undefined}>
				{#snippet actions()}
					<Button size="sm" onclick={() => openUser(null)}>{m.settings_add_user()}</Button>
				{/snippet}
			</SectionHeader>
			<Text as="p" tone="muted" size="sm">
				{m.settings_users_passkeys_note()}
			</Text>
			{#if users.users.length === 0}
				<Text as="p" tone="muted" size="sm">{m.settings_no_users()}</Text>
			{:else}
				<ul class="plain-list rows">
					{#each users.users as user (user.name)}
						<li class="user">
							<div class="head">
								<div class="grow">
									<div class="line">
										<Text weight="medium" wrap="anywhere">{user.name}</Text>
										<Badge size="xs" tone={user.role === 'admin' ? 'violet' : 'muted'}>{user.role}</Badge>
									</div>
									<div class="line">
										{#if user.password}
											<Badge size="xs" tone="muted" icon="lock">{m.settings_badge_password()}</Badge>
										{:else if user.passkeys.length === 0 && user.invited_until && new Date(user.invited_until) > new Date()}
											<Badge size="xs" tone="muted">{m.settings_badge_invited()}</Badge>
										{:else if user.passkeys.length === 0}
											<Badge size="xs" tone="warn">{m.settings_badge_cannot_sign_in()}</Badge>
										{/if}
										<Text size="sm" tone="muted">{passkeyCount(user.passkeys.length)}</Text>
									</div>
								</div>
								<Button size="sm" onclick={() => openUser(user)}>{m.settings_edit()}</Button>
								{#if user.name === session.me?.name}
									<Button size="sm" href={resolve('/account')}>{m.settings_your_passkeys()}</Button>
								{:else}
									{#if canInvite && !user.password && user.passkeys.length === 0}
										<Button size="sm" onclick={() => invite(user.name)}>{m.settings_invite_link()}</Button>
									{/if}
									<Button size="sm" onclick={() => openReset(user)}>
										{user.password ? m.settings_reset_password() : m.settings_set_password()}
									</Button>
								{/if}
								<Button
									size="sm"
									variant="danger"
									onclick={() => {
										removing = user;
										removeOpen = true;
									}}
								>
									{m.settings_remove()}
								</Button>
							</div>
							<div class="tokens">
								{#if user.tokens.length === 0}
									<Text size="sm" tone="faint">{m.settings_no_token()}</Text>
								{:else}
									<ul class="plain-list">
										{#each user.tokens as token (token.name)}
											<li class="token">
												<Text size="sm" wrap="anywhere">{token.name}</Text>
												<Badge size="xs" tone="muted">{token.scope}</Badge>
												{#if token.expires === null}
													<Text size="sm" tone="muted">{m.settings_token_never_expires()}</Text>
												{:else if isExpired(token)}
													<Badge size="xs" tone="warn">{m.settings_token_expired()}</Badge>
												{:else}
													<Text size="sm" tone="muted">
														{m.settings_token_expires_at()} <Timestamp value={token.expires} mode="relative" size="sm" tone="muted" />
													</Text>
												{/if}
												<IconButton
													icon="trash"
													label={m.settings_revoke_token_label({ name: token.name, user: user.name })}
													variant="ghost"
													box="sm"
													hoverDanger
													onclick={() => {
														revoking = { user: user.name, token: token.name };
														revokeOpen = true;
													}}
												/>
											</li>
										{/each}
									</ul>
								{/if}
								<div>
									<Button size="sm" variant="ghost" onclick={() => openToken(user)}>
										{m.settings_add_token()}
									</Button>
								</div>
							</div>
						</li>
					{/each}
				</ul>
			{/if}
		</Stack>

		<ScannerHosts />

		<Connectors />

		<Text as="p" tone="faint" size="xs">
			{journalNote[0]}<Link href={resolve('/activity')}>{m.settings_journal_activity_link()}</Link
			>{journalNote[1]}
		</Text>
	{/if}
</div>

<Modal
	bind:open={userOpen}
	title={editing ? m.settings_edit_user_title({ name: editing.name }) : m.settings_add_user()}
	busy={userBusy}
>
	{#snippet body()}
		<Stack gap="var(--sp-3)">
			{#if !editing}
				<Field label={m.settings_name()} for="{uid}-name">
					<Input id="{uid}-name" bind:value={userName} autocomplete="off" />
				</Field>
				{#if leftLibrary}
					<Callout tone="warn" title={m.settings_left_library_title({ name: userName.trim() })}>
						{m.settings_left_library_body()}
					</Callout>
					<Checkbox
						label={m.settings_left_library_confirm({ name: userName.trim() })}
						bind:checked={userKeepsLibrary}
					/>
				{/if}
			{/if}
			<Field label={m.settings_role()} for="{uid}-role" hint={m.settings_role_hint()}>
				<Select id="{uid}-role" bind:value={userRole} options={ROLES} />
			</Field>
			{#if !editing && canInvite}
				<Checkbox label={m.settings_with_password()} bind:checked={userWithPassword} />
				{#if !userWithPassword}
					<Text as="p" tone="muted" size="sm">{m.settings_invite_hint()}</Text>
				{/if}
			{/if}
			{#if asksPassword}
				<Field
					label={m.settings_first_password()}
					for="{uid}-password"
					hint={m.settings_first_password_hint()}
				>
					<Input
						id="{uid}-password"
						type="password"
						bind:value={userPassword}
						autocomplete="new-password"
					/>
				</Field>
				<Field label={m.settings_password_again()} for="{uid}-password-again">
					<Input
						id="{uid}-password-again"
						type="password"
						bind:value={userConfirm}
						autocomplete="new-password"
					/>
				</Field>
			{/if}
			{#if userFailure}
				<Text as="p" tone="danger" size="sm" role="alert">{userFailure}</Text>
			{/if}
		</Stack>
	{/snippet}
	{#snippet footer()}
		<Button onclick={() => (userOpen = false)} disabled={userBusy}>{m.settings_cancel()}</Button>
		<Button variant="primary" loading={userBusy} onclick={saveUser}>
			{editing ? m.settings_save() : m.settings_add_user()}
		</Button>
	{/snippet}
</Modal>

<Modal
	bind:open={inviteOpen}
	onclose={closeInvite}
	title={m.settings_invite_title({ name: inviting ?? '' })}
>
	{#snippet body()}
		<Stack gap="var(--sp-3)">
			<Callout tone="warn" title={m.settings_invite_copy_title()}>
				{m.settings_invite_copy_body({ name: inviting ?? '' })}
			</Callout>
			<div class="secret">
				<Text mono wrap="anywhere" grow>{link}</Text>
				<CopyButton text={link} label={m.settings_invite_copy()} />
			</div>
		</Stack>
	{/snippet}
	{#snippet footer()}
		<Button variant="primary" onclick={closeInvite}>{m.settings_done()}</Button>
	{/snippet}
</Modal>

<Modal
	bind:open={tokenOpen}
	onclose={closeToken}
	title={tokenUser ? m.settings_new_token_for({ name: tokenUser.name }) : m.settings_new_token()}
	busy={tokenBusy}
>
	{#snippet body()}
		{#if secret}
			<Stack gap="var(--sp-3)">
				<Callout tone="warn" title={m.settings_copy_token_title()}>
					{m.settings_copy_token_body()}
				</Callout>
				<div class="secret">
					<Text mono wrap="anywhere" grow>{secret}</Text>
					<CopyButton text={secret} label={m.settings_copy_token()} />
				</div>
				<Text as="p" tone="muted" size="sm">{m.settings_token_usage()}</Text>
			</Stack>
		{:else}
			<Stack gap="var(--sp-3)">
				<Field label={m.settings_name()} for="{uid}-token" hint={m.settings_token_name_hint()}>
					<Input id="{uid}-token" bind:value={tokenName} placeholder={m.settings_token_name_placeholder()} autocomplete="off" />
				</Field>
				<Field label={m.settings_scope()} for="{uid}-scope">
					<Select id="{uid}-scope" bind:value={tokenScope} options={SCOPES} />
				</Field>
				<Field label={m.settings_expires()} for="{uid}-expires" hint={m.settings_expires_hint()}>
					<Input id="{uid}-expires" type="date" bind:value={tokenExpiry} />
				</Field>
				{#if tokenFailure}
					<Text as="p" tone="danger" size="sm" role="alert">{tokenFailure}</Text>
				{/if}
			</Stack>
		{/if}
	{/snippet}
	{#snippet footer()}
		{#if secret}
			<Button variant="primary" onclick={closeToken}>{m.settings_done()}</Button>
		{:else}
			<Button onclick={closeToken} disabled={tokenBusy}>{m.settings_cancel()}</Button>
			<Button variant="primary" loading={tokenBusy} onclick={addToken}>{m.settings_create_token()}</Button>
		{/if}
	{/snippet}
</Modal>

<Modal
	bind:open={resetOpen}
	title={resetting ? m.settings_password_of({ name: resetting.name }) : m.settings_password()}
	busy={resetBusy}
>
	{#snippet body()}
		<Stack gap="var(--sp-3)">
			<Text as="p" tone="muted" size="sm">
				{m.settings_reset_note()}
			</Text>
			<Field label={m.settings_new_password()} for="{uid}-reset" hint={m.settings_new_password_hint()}>
				<Input id="{uid}-reset" type="password" bind:value={resetPassword} autocomplete="new-password" />
			</Field>
			<Field label={m.settings_new_password_again()} for="{uid}-reset-again">
				<Input
					id="{uid}-reset-again"
					type="password"
					bind:value={resetConfirm}
					autocomplete="new-password"
				/>
			</Field>
			{#if resetFailure}
				<Text as="p" tone="danger" size="sm" role="alert">{resetFailure}</Text>
			{/if}
		</Stack>
	{/snippet}
	{#snippet footer()}
		<Button onclick={() => (resetOpen = false)} disabled={resetBusy}>{m.settings_cancel()}</Button>
		<Button variant="primary" loading={resetBusy} onclick={saveReset}>{m.settings_set_password()}</Button>
	{/snippet}
</Modal>

<ConfirmModal
	bind:open={removeOpen}
	title={m.settings_remove_user_title()}
	message={removing ? m.settings_remove_user_message({ name: removing.name }) : ''}
	confirmLabel={m.settings_remove()}
	tone="danger"
	onconfirm={removeUser}
/>

<ConfirmModal
	bind:open={revokeOpen}
	title={m.settings_revoke_token_title()}
	message={revoking
		? m.settings_revoke_token_message({ name: revoking.token, user: revoking.user })
		: ''}
	confirmLabel={m.settings_revoke()}
	tone="danger"
	onconfirm={revokeToken}
/>

<style>
	.narrow {
		max-inline-size: 56rem;
	}
	.rows > li {
		display: flex;
		flex-direction: column;
		gap: var(--sp-2);
		padding-block: var(--sp-3);
	}
	.rows > li + li {
		border-block-start: 1px solid var(--border);
	}
	.head,
	.line,
	.token,
	.secret {
		display: flex;
		align-items: center;
		gap: var(--sp-2);
	}
	.head {
		gap: var(--sp-3);
		flex-wrap: wrap;
	}
	.head > .grow {
		flex-basis: 12rem;
	}
	.line {
		flex-wrap: wrap;
	}
	.grow {
		display: flex;
		flex-direction: column;
		flex: 1;
		min-inline-size: 0;
	}
	.tokens {
		display: flex;
		flex-direction: column;
		gap: var(--sp-1);
		padding-inline-start: var(--sp-4);
	}
	.secret {
		padding: var(--sp-2) var(--sp-3);
		border-radius: var(--r-md);
		background: var(--bg-elevated-2);
	}
</style>
