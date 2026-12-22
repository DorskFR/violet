import { createPasskey, getPasskey, startAutofill } from '@dorsk/kagi';
import { m } from '#lib/paraglide/messages.js';
import { api, type Me, type Passkey } from './api';

/** Creates the first account, the admin, with a passkey of this device and the setup token. */
export async function signUp(name: string, token: string): Promise<Me> {
	const { ceremony, options } = await api.setupStart(name, token);
	return api.setupFinish(ceremony, await createPasskey(options), token);
}

/** Gives the user an invite link is for their first passkey, of this device, and signs them in. */
export async function acceptInvite(token: string): Promise<Me> {
	const { ceremony, options } = await api.inviteStart(token);
	return api.inviteFinish(ceremony, await createPasskey(options), token);
}

/** Without a name, the device offers the passkeys it holds for violet. */
export async function signInWithPasskey(name?: string): Promise<Me> {
	const { ceremony, options } = await api.passkeyLoginStart(name);
	const credential = await getPasskey(options);
	if (!credential) throw new Error(m.passkeys_none_chosen());
	return api.passkeyLoginFinish(ceremony, credential);
}

/**
 * Offers the passkeys of this device in the name field's autofill until one is picked, then
 * signs in with it. Returns the function that stops it; a button prompt takes over by itself.
 */
export function offerAutofill(
	signedIn: (me: Me) => void | Promise<void>,
	failed: (e: unknown) => void,
): () => void {
	return startAutofill(
		() => api.passkeyAutofillStart(),
		async ({ ceremony }, credential) => {
			await signedIn(await api.passkeyLoginFinish(ceremony, credential));
		},
		failed,
	);
}

/** Adds a passkey of this device to the signed-in account; unnamed, it is named after the browser. */
export async function addPasskey(name?: string): Promise<Passkey> {
	const { ceremony, options } = await api.passkeyAddStart(name);
	const credential = await createPasskey(options);
	const { passkey } = await api.passkeyAddFinish(ceremony, credential);
	return passkey;
}
