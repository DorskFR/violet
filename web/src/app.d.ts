declare global {
	namespace App {}
	/** What the Android app offers its page. */
	interface Window {
		genkan?: {
			signIn(): Promise<void>;
			takeSignIn(): Promise<{ code: string; secret: string } | null>;
			onSignedIn(listener: () => void): void;
			links(): Promise<{ known: boolean; here: boolean }>;
			chooseLinks(): Promise<void>;
		};
	}
	const __UI_VERSION__: string;
}

export {};
