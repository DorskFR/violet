import { m } from '#lib/paraglide/messages.js';
import type { DocumentPatch, Fact, Sidecar } from './api';
import { amountToInput, isIsoDate, parseAmount, parseTags } from './format';

export type FactDraft = { key: string; value: string; amount: string; currency: string };

export type Draft = {
	title: string;
	area: string;
	doc_type: string;
	issuer: string;
	date: string;
	tags: string;
	facts: FactDraft[];
};

export type DraftErrors = Partial<Record<'title' | 'area' | 'doc_type' | 'date', string>> & {
	facts?: Record<number, string>;
};

export function draftOf(sidecar: Sidecar): Draft {
	return {
		title: sidecar.title,
		area: sidecar.area,
		doc_type: sidecar.doc_type,
		issuer: sidecar.issuer ?? '',
		date: sidecar.date ?? '',
		tags: sidecar.tags.join(', '),
		facts: sidecar.facts.map((f) => ({
			key: f.key,
			value: f.value,
			amount: amountToInput(f.amount_minor, f.currency),
			currency: f.currency ?? '',
		})),
	};
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** `draft`, begun on `before`, moved onto `now`: what was not edited takes the new values. */
export function rebase(draft: Draft, before: Sidecar, now: Sidecar): Draft {
	const [begun, current] = [draftOf(before), draftOf(now)];
	const pick = <K extends keyof Draft>(key: K): Draft[K] =>
		same(draft[key], begun[key]) ? current[key] : draft[key];
	return {
		title: pick('title'),
		area: pick('area'),
		doc_type: pick('doc_type'),
		issuer: pick('issuer'),
		date: pick('date'),
		tags: pick('tags'),
		facts: pick('facts'),
	};
}

/** The fields of `draft` that differ from `sidecar`, or the reasons it cannot be saved. */
export function patchOf(
	sidecar: Sidecar,
	draft: Draft,
): { patch: DocumentPatch; errors: null } | { patch: null; errors: DraftErrors } {
	const errors: DraftErrors = {};
	const title = draft.title.trim();
	const area = draft.area.trim();
	const docType = draft.doc_type.trim();
	const date = draft.date.trim();
	if (!title) errors.title = m.metadata_error_title();
	if (!area) errors.area = m.metadata_error_area();
	else if (/[/\\]/.test(area)) errors.area = m.metadata_error_area_slash();
	if (!docType) errors.doc_type = m.metadata_error_doc_type();
	if (date && !isIsoDate(date)) errors.date = m.metadata_error_date();

	const facts: Fact[] = [];
	const factErrors: Record<number, string> = {};
	draft.facts.forEach((f, i) => {
		const key = f.key.trim();
		const value = f.value.trim();
		const amountText = f.amount.trim();
		const currency = f.currency.trim().toUpperCase();
		if (!key && !value && !amountText) return;
		if (!key) {
			factErrors[i] = m.metadata_error_fact_key();
			return;
		}
		let amount: number | null = null;
		if (amountText) {
			if (!currency) {
				factErrors[i] = m.metadata_error_fact_currency();
				return;
			}
			amount = parseAmount(amountText, currency);
			if (amount === null) {
				factErrors[i] = m.metadata_error_fact_amount();
				return;
			}
		}
		facts.push({
			key,
			value: value || amountText,
			amount_minor: amount,
			currency: amount === null ? null : currency,
		});
	});
	if (Object.keys(factErrors).length) errors.facts = factErrors;
	if (Object.keys(errors).length) return { patch: null, errors };

	const patch: DocumentPatch = {};
	if (title !== sidecar.title) patch.title = title;
	if (area !== sidecar.area) patch.area = area;
	if (docType !== sidecar.doc_type) patch.doc_type = docType;
	const issuer = draft.issuer.trim() || null;
	if (issuer !== sidecar.issuer) patch.issuer = issuer;
	if ((date || null) !== sidecar.date) patch.date = date || null;
	const tags = parseTags(draft.tags);
	if (!same(tags, sidecar.tags)) patch.tags = tags;
	if (!same(facts, sidecar.facts)) patch.facts = facts;
	return { patch, errors: null };
}

export function factLabel(key: string): string {
	const text = key.replace(/_/g, ' ').trim();
	return text ? text[0]?.toUpperCase() + text.slice(1) : key;
}
