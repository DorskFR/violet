import { m } from '#lib/paraglide/messages.js';
import type { Action, DocRef, Entry } from './api';
import { fileName } from './format';

export type AffectedDocument = {
	id: string;
	label: string;
	/** The document no longer exists under this id once the action has run. */
	gone: boolean;
};

const ref = ([id, path]: DocRef, gone = false): AffectedDocument => ({
	id,
	label: fileName(path),
	gone,
});

export function affectedDocuments(action: Action): AffectedDocument[] {
	switch (action.kind) {
		case 'ingest':
			return action.documents.map((d) => ref(d));
		case 'duplicate':
			return [{ id: action.of, label: m.activity_lib_existing_copy(), gone: false }];
		case 'split':
			return [ref(action.from, true), ...action.into.map((d) => ref(d))];
		case 'merge':
			return [...action.originals.map(([, id, path]) => ref([id, path], true)), ref(action.into)];
		case 'edit_pages':
			return [ref(action.document)];
		case 'update':
		case 'replace':
			return [ref([action.document, action.to])];
		case 'delete':
			return [ref(action.document, true)];
		case 'not_duplicate':
			return action.documents.map((d) => ref(d));
		case 'settings':
		case 'undo':
			return [];
	}
}

export const ACTION_LABEL: Record<Action['kind'], string> = {
	get ingest() {
		return m.activity_lib_action_ingest();
	},
	get duplicate() {
		return m.activity_lib_action_duplicate();
	},
	get split() {
		return m.activity_lib_action_split();
	},
	get merge() {
		return m.activity_lib_action_merge();
	},
	get edit_pages() {
		return m.activity_lib_action_edit_pages();
	},
	get update() {
		return m.activity_lib_action_update();
	},
	get delete() {
		return m.activity_lib_action_delete();
	},
	get replace() {
		return m.activity_lib_action_replace();
	},
	get not_duplicate() {
		return m.activity_lib_action_not_duplicate();
	},
	get settings() {
		return m.activity_lib_action_settings();
	},
	get undo() {
		return m.activity_lib_action_undo();
	},
};

/** `user` is the default user, which is how entries written before named users read. */
export function actorLabel(entry: Pick<Entry, 'actor' | 'on_behalf_of'>): string {
	if (entry.actor === 'agent')
		return entry.on_behalf_of
			? m.activity_lib_actor_agent_for({ name: entry.on_behalf_of })
			: 'violet';
	if (entry.actor === 'user') return m.activity_lib_actor_you();
	if (entry.actor.startsWith('user:'))
		return entry.actor.slice('user:'.length) || m.activity_lib_actor_you();
	return entry.actor;
}
