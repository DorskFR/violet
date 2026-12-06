<script lang="ts">
	import { Field, Input, Select, Stack, Text, Toggle } from '@dorsk/tsumikit';
	import type { Facet, Facets } from '#lib/api';
	import { currencyChoices } from '#lib/format';
	import { m } from '#lib/paraglide/messages.js';
	import { type Filters, toggleTag, withYear, yearOf } from '#lib/query';

	let {
		filters,
		facets,
		onchange,
	}: { filters: Filters; facets: Facets | null; onchange: (next: Filters) => void } = $props();

	const TAG_LIMIT = 16;
	const uid = $props.id();

	function options(list: Facet[] | undefined, any: string, selected: string) {
		const known = list ?? [];
		const out = [
			{ value: '', label: any },
			...known.map((f) => ({ value: f.value, label: m.facets_option_count({ value: f.value, count: f.count }) })),
		];
		if (selected && !known.some((f) => f.value === selected)) {
			out.push({ value: selected, label: selected });
		}
		return out;
	}

	const year = $derived(yearOf(filters));
	const tags = $derived.by(() => {
		const top = (facets?.tags ?? []).slice(0, TAG_LIMIT);
		const extra = filters.tags
			.filter((t) => !top.some((f) => f.value === t))
			.map((value) => ({ value, count: 0 }));
		return [...extra, ...top];
	});
	const currencies = $derived([
		{ value: '', label: m.facets_any() },
		...currencyChoices(facets?.currencies, filters.currency).map((c) => ({ value: c, label: c })),
	]);

	const set = (patch: Partial<Filters>) => onchange({ ...filters, ...patch });
	const value = (e: Event) => (e.currentTarget as HTMLInputElement | HTMLSelectElement).value;
</script>

<Stack gap="var(--sp-3)">
	<Field label={m.facets_area()} for="{uid}-area">
		<Select
			id="{uid}-area"
			value={filters.area}
			options={options(facets?.areas, m.facets_any_area(), filters.area)}
			onchange={(e) => set({ area: value(e) })}
		/>
	</Field>
	<Field label={m.facets_type()} for="{uid}-type">
		<Select
			id="{uid}-type"
			value={filters.type}
			options={options(facets?.doc_types, m.facets_any_type(), filters.type)}
			onchange={(e) => set({ type: value(e) })}
		/>
	</Field>
	<Field label={m.facets_issuer()} for="{uid}-issuer">
		<Select
			id="{uid}-issuer"
			value={filters.issuer}
			options={options(facets?.issuers, m.facets_any_issuer(), filters.issuer)}
			onchange={(e) => set({ issuer: value(e) })}
		/>
	</Field>
	<Field label={m.facets_year()} for="{uid}-year">
		<Select
			id="{uid}-year"
			value={year}
			options={options(facets?.years, m.facets_any_year(), year)}
			onchange={(e) => onchange(withYear(filters, value(e)))}
		/>
	</Field>
	<div class="pair">
		<Field label={m.facets_from()} for="{uid}-from">
			<Input
				id="{uid}-from"
				type="date"
				value={filters.from}
				max={filters.to || undefined}
				onchange={(e) => set({ from: value(e) })}
			/>
		</Field>
		<Field label={m.facets_to()} for="{uid}-to">
			<Input
				id="{uid}-to"
				type="date"
				value={filters.to}
				min={filters.from || undefined}
				onchange={(e) => set({ to: value(e) })}
			/>
		</Field>
	</div>
	<div class="amount">
		<Field label={m.facets_amount_from()} for="{uid}-min">
			<Input
				id="{uid}-min"
				inputmode="decimal"
				placeholder="0"
				value={filters.min}
				onchange={(e) => set({ min: value(e).trim() })}
			/>
		</Field>
		<Field label={m.facets_amount_to()} for="{uid}-max">
			<Input
				id="{uid}-max"
				inputmode="decimal"
				placeholder={m.facets_amount_any()}
				value={filters.max}
				onchange={(e) => set({ max: value(e).trim() })}
			/>
		</Field>
		<Field label={m.facets_currency()} for="{uid}-currency">
			<Select
				id="{uid}-currency"
				value={filters.currency}
				options={currencies}
				onchange={(e) => set({ currency: value(e) })}
			/>
		</Field>
	</div>
	{#if tags.length}
		<Stack gap="var(--sp-2)">
			<Text variant="label" tone="muted" id="{uid}-tags">{m.facets_tags()}</Text>
			<div class="tags" role="group" aria-labelledby="{uid}-tags">
				{#each tags as tag (tag.value)}
					<Toggle
						pill
						size="sm"
						pressed={filters.tags.includes(tag.value)}
						onclick={() => onchange(toggleTag(filters, tag.value))}
					>
						{tag.value}
						{#if tag.count}<Text tone="faint" size="xs" numeric>{tag.count}</Text>{/if}
					</Toggle>
				{/each}
			</div>
		</Stack>
	{/if}
</Stack>

<style>
	.pair {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--sp-2);
	}
	.amount {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) minmax(5rem, auto);
		gap: var(--sp-2);
	}
	.tags {
		display: flex;
		flex-wrap: wrap;
		gap: var(--sp-1);
	}
</style>
