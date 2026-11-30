<script lang="ts">
	import { Button, Field, SectionHeader, Skeleton, Stack, Text, Textarea, toasts } from '@dorsk/tsumikit';
	import { api, errorMessage } from '#lib/api';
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
			loadError = errorMessage(e, 'The scanner hosts could not be loaded.');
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
			toasts.ok(
				answer.hosts.length === 1 ? '1 scanner host saved' : `${answer.hosts.length} scanner hosts saved`,
			);
		} catch (e) {
			saveError = errorMessage(e, 'The scanner hosts could not be saved.');
		} finally {
			saving = false;
		}
	}
</script>

<Stack gap="var(--sp-2)">
	<SectionHeader title="Scanners" level={2} size="sm" count={hosts?.length || undefined} />
	<Text as="p" tone="muted" size="sm">
		The machines running a SANE daemon (saned) that the Scan page reads pages from. violet connects
		to no other host.
	</Text>
	{#if loadError && !hosts}
		<Text as="p" tone="danger" size="sm" role="alert">{loadError}</Text>
		<div>
			<Button size="sm" onclick={load}>Try again</Button>
		</div>
	{:else if !hosts}
		<Skeleton lines={3} />
	{:else}
		<Field
			label="Scanner hosts"
			for="{uid}-hosts"
			hint="One per line, as host or host:port; the port is {SCAN_PORT} when left out. IPv6 addresses go in brackets."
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
				Save scanner hosts
			</Button>
		</div>
	{/if}
</Stack>
