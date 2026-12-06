<script lang="ts">
	import { Button, Field, SectionHeader, Skeleton, Stack, Text, Textarea, toasts } from '@dorsk/tsumikit';
	import { api, errorMessage } from '#lib/api';
	import { m } from '#lib/paraglide/messages.js';
	import { parseHosts, SCAN_PORT } from '#lib/scan';

	const uid = $props.id();
	const EXAMPLE = 'scanner.lan\n192.168.1.20:6566';

	let hosts = $state<string[] | null>(null);
	let text = $state('');
	let loadError = $state('');
	let saveError = $state('');
	let saving = $state(false);

	const dirty = $derived(
		hosts !== null && JSON.stringify(parseHosts(text)) !== JSON.stringify(hosts),
	);

	async function load() {
		try {
			const answer = await api.scannerHosts();
			hosts = answer.hosts;
			text = answer.hosts.join('\n');
			loadError = '';
		} catch (e) {
			loadError = errorMessage(e, m.scanner_hosts_load_failed());
		}
	}

	$effect(() => {
		load();
	});

	async function save() {
		saving = true;
		saveError = '';
		try {
			const answer = await api.saveScannerHosts(parseHosts(text));
			hosts = answer.hosts;
			text = answer.hosts.join('\n');
			toasts.ok(m.scanner_hosts_saved({ count: answer.hosts.length }));
		} catch (e) {
			saveError = errorMessage(e, m.scanner_hosts_save_failed());
		} finally {
			saving = false;
		}
	}
</script>

<Stack gap="var(--sp-2)">
	<SectionHeader title={m.scanner_hosts_title()} level={2} size="sm" count={hosts?.length || undefined} />
	<Text as="p" tone="muted" size="sm">
		{m.scanner_hosts_intro()}
	</Text>
	{#if loadError && !hosts}
		<Text as="p" tone="danger" size="sm" role="alert">{loadError}</Text>
		<div>
			<Button size="sm" onclick={load}>{m.common_try_again()}</Button>
		</div>
	{:else if !hosts}
		<Skeleton lines={3} />
	{:else}
		<Field
			label={m.scanner_hosts_label()}
			for="{uid}-hosts"
			hint={m.scanner_hosts_hint({ port: SCAN_PORT })}
			error={saveError || undefined}
		>
			<Textarea
				id="{uid}-hosts"
				bind:value={text}
				mono
				autoresize
				rows={3}
				placeholder={EXAMPLE}
				spellcheck={false}
				invalid={!!saveError}
				oninput={() => (saveError = '')}
			/>
		</Field>
		<div>
			<Button size="sm" variant="primary" disabled={!dirty} loading={saving} onclick={save}>
				{m.scanner_hosts_save()}
			</Button>
		</div>
	{/if}
</Stack>
