export const UI_VERSION: string = __UI_VERSION__;

export const meta = $state({ server: '', feedbackUrl: '' });

async function read(path: string): Promise<Record<string, unknown>> {
	const answer = await fetch(path, { headers: { accept: 'application/json' } });
	if (!answer.ok) throw new Error(`${path}: ${answer.status}`);
	return answer.json();
}

export async function loadMeta(): Promise<void> {
	const [version, config] = await Promise.allSettled([read('/version'), read('/ui-config')]);
	if (version.status === 'fulfilled' && typeof version.value.version === 'string') {
		meta.server = version.value.version;
	}
	if (config.status === 'fulfilled' && typeof config.value.feedback_url === 'string') {
		meta.feedbackUrl = config.value.feedback_url;
	}
}
