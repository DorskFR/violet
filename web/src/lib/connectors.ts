import { m } from '#lib/paraglide/messages.js';
import type { Connector, ConnectorAuth, ConnectorKind, ConnectorOption } from './api.ts';

const DAYS: Record<string, () => string> = {
	mon: m.connectors_day_mon,
	tue: m.connectors_day_tue,
	wed: m.connectors_day_wed,
	thu: m.connectors_day_thu,
	fri: m.connectors_day_fri,
	sat: m.connectors_day_sat,
	sun: m.connectors_day_sun,
};
const EVERY: Record<string, (inputs: { count: number }) => string> = {
	m: m.connectors_schedule_every_minutes,
	h: m.connectors_schedule_every_hours,
	d: m.connectors_schedule_every_days,
};

/** A schedule of a connector in words; clock times are in `offset` (`+09:00`). */
export function scheduleText(schedule: string, offset: string | null): string {
	const [kind, first, second] = schedule.split(' ');
	const zone = !offset || offset === '+00:00' ? 'UTC' : `UTC${offset}`;
	const every = /^(\d+)([mhd])$/.exec(first ?? '');
	const unit = EVERY[every?.[2] ?? ''];
	if (kind === 'every' && every && unit) return unit({ count: Number(every[1]) });
	if (kind === 'daily' && first) return m.connectors_schedule_daily({ at: first, zone });
	const day = first ? DAYS[first] : undefined;
	if (kind === 'weekly' && second && day) {
		return m.connectors_schedule_weekly({ day: day(), at: second, zone });
	}
	if (kind === 'monthly' && first && second && Number(first) > 0) {
		return m.connectors_schedule_monthly({ day: Number(first), at: second, zone });
	}
	return schedule;
}

export const AUTH_LABEL: Record<ConnectorAuth, string> = {
	get ready() {
		return m.connectors_auth_ready();
	},
	get needs_code() {
		return m.connectors_auth_needs_code();
	},
	get needs_login() {
		return m.connectors_auth_needs_login();
	},
};

/** What the last run did, in a few words. */
export function runSummary(connector: Pick<Connector, 'last_report' | 'counts'>): string {
	const { ingested, skipped, failed } = connector.counts;
	const parts = [m.connectors_run_fetched({ count: ingested })];
	if (skipped) parts.push(m.connectors_run_skipped({ count: skipped }));
	if (failed) parts.push(m.connectors_run_failed({ count: failed }));
	const last = connector.last_report;
	if (last) {
		parts.push(
			last.ingested
				? m.connectors_run_new_last_run({ count: last.ingested })
				: m.connectors_run_nothing_new_last_run(),
		);
	}
	return parts.join(', ');
}

/** A schedule as the form asks for it; `scheduleOf` writes it back. */
export type ScheduleParts = {
	every: 'interval' | 'daily' | 'weekly' | 'monthly';
	count: string;
	unit: string;
	weekday: string;
	monthDay: string;
	at: string;
};

const choice = (value: string, label: () => string) => ({
	value,
	get label() {
		return label();
	},
});

export const FREQUENCIES = [
	choice('interval', m.connectors_frequency_interval),
	choice('daily', m.connectors_frequency_daily),
	choice('weekly', m.connectors_frequency_weekly),
	choice('monthly', m.connectors_frequency_monthly),
];
export const INTERVAL_UNITS = [
	choice('m', m.connectors_unit_minutes),
	choice('h', m.connectors_unit_hours),
	choice('d', m.connectors_unit_days),
];
export const WEEKDAYS = Object.entries(DAYS).map(([value, label]) => choice(value, label));

const CLOCK = /^\d{2}:\d{2}$/;

/** The parts of a schedule; one it does not know reads as every day at 09:00. */
export function scheduleParts(schedule: string): ScheduleParts {
	const parts: ScheduleParts = {
		every: 'daily',
		count: '6',
		unit: 'h',
		weekday: 'mon',
		monthDay: '1',
		at: '09:00',
	};
	const [kind, first, second] = schedule.trim().split(/\s+/);
	const interval = /^(\d+)([mhd])$/.exec(first ?? '');
	if (kind === 'every' && interval) {
		return { ...parts, every: 'interval', count: interval[1] ?? '', unit: interval[2] ?? 'h' };
	}
	if (kind === 'daily' && CLOCK.test(first ?? '')) return { ...parts, at: first ?? '' };
	if (kind === 'weekly' && first && DAYS[first] && CLOCK.test(second ?? '')) {
		return { ...parts, every: 'weekly', weekday: first, at: second ?? '' };
	}
	if (kind === 'monthly' && /^\d+$/.test(first ?? '') && CLOCK.test(second ?? '')) {
		return { ...parts, every: 'monthly', monthDay: first ?? '', at: second ?? '' };
	}
	return parts;
}

export function scheduleOf(parts: ScheduleParts): string {
	const at = parts.at.slice(0, 5);
	if (parts.every === 'interval') return `every ${String(parts.count).trim()}${parts.unit}`;
	if (parts.every === 'weekly') return `weekly ${parts.weekday} ${at}`;
	if (parts.every === 'monthly') return `monthly ${String(parts.monthDay).trim()} ${at}`;
	return `daily ${at}`;
}

/** `+09:00` for a zone `minutesBehind` UTC, as `Date.getTimezoneOffset` counts them (-540). */
export function offsetText(minutesBehind: number): string {
	const minutes = Math.abs(Math.round(minutesBehind));
	const two = (n: number) => String(n).padStart(2, '0');
	return `${minutesBehind > 0 ? '-' : '+'}${two(Math.floor(minutes / 60))}:${two(minutes % 60)}`;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
	typeof value === 'object' && value !== null && !Array.isArray(value);

/** A list as the form shows it and reads it back: its entries separated by commas. */
const listText = (value: unknown) => (Array.isArray(value) ? value.join(', ') : '');
const listOf = (text: unknown) =>
	String(text ?? '')
		.split(',')
		.map((entry) => entry.trim())
		.filter(Boolean);

/**
 * What the form shows for `options`: what is `stored`, or else the default of each. Numbers and
 * lists are text while they are edited; a group is one entry per stored one, never fewer than
 * its `min`.
 */
export function optionValues(
	options: ConnectorOption[],
	stored: Record<string, unknown> = {},
): Record<string, unknown> {
	const values: Record<string, unknown> = {};
	for (const option of options) {
		const kept = stored[option.name];
		const known = kept !== undefined && kept !== null;
		switch (option.type) {
			case 'text':
				values[option.name] = known ? String(kept) : (option.default ?? '');
				break;
			case 'number':
				values[option.name] = String(known ? kept : (option.default ?? ''));
				break;
			case 'boolean':
				values[option.name] = typeof kept === 'boolean' ? kept : option.default;
				break;
			case 'choice':
				values[option.name] = typeof kept === 'string' ? kept : option.default;
				break;
			case 'choices':
				values[option.name] = Array.isArray(kept) ? [...kept] : [...option.default];
				break;
			case 'date':
				values[option.name] = typeof kept === 'string' ? kept : '';
				break;
			case 'text_list':
				values[option.name] = listText(kept);
				break;
			case 'group': {
				const entries = (Array.isArray(kept) ? kept : []).map((entry) =>
					optionValues(option.fields, isRecord(entry) ? entry : {}),
				);
				while (entries.length < option.min) entries.push(optionValues(option.fields));
				values[option.name] = entries;
				break;
			}
		}
	}
	return values;
}

/** What the form of a kind starts from: the default of each of its options. */
export function optionDefaults(kind: ConnectorKind | undefined): Record<string, unknown> {
	return optionValues(kind?.options ?? []);
}

/**
 * What to send for `options` from what the form holds: chosen values in the order of their
 * choices, empty texts, numbers and dates left out, and nothing the options do not name.
 */
export function optionsSent(
	options: ConnectorOption[],
	values: Record<string, unknown>,
): Record<string, unknown> {
	const sent: Record<string, unknown> = {};
	for (const option of options) {
		const value = values[option.name];
		const text = typeof value === 'string' || typeof value === 'number' ? String(value).trim() : '';
		switch (option.type) {
			case 'text':
			case 'date':
				if (text) sent[option.name] = text;
				break;
			case 'number':
				if (text) sent[option.name] = Number.isNaN(Number(text)) ? text : Number(text);
				break;
			case 'boolean':
				sent[option.name] = value === true;
				break;
			case 'choice':
				sent[option.name] = option.choices.some((c) => c.value === value) ? value : option.default;
				break;
			case 'choices': {
				const chosen = Array.isArray(value) ? value : option.default;
				sent[option.name] = option.choices.map((c) => c.value).filter((v) => chosen.includes(v));
				break;
			}
			case 'text_list':
				sent[option.name] = listOf(value);
				break;
			case 'group':
				sent[option.name] = (Array.isArray(value) ? value : [])
					.filter(isRecord)
					.map((entry) => optionsSent(option.fields, entry));
				break;
		}
	}
	return sent;
}

export function optionsOf(
	kind: ConnectorKind | undefined,
	values: Record<string, unknown>,
): Record<string, unknown> {
	return optionsSent(kind?.options ?? [], values);
}
