<script lang="ts">
	import { FileButton } from '@dorsk/tsumikit';

	let {
		onfiles,
		label,
		camera = false,
		multiple = false,
		small = false,
		variant = 'default',
		disabled = false,
	}: {
		onfiles: (files: File[]) => void;
		label: string;
		/** Opens the camera at once where there is one; else the files. */
		camera?: boolean;
		multiple?: boolean;
		small?: boolean;
		variant?: 'default' | 'primary';
		disabled?: boolean;
	} = $props();

	function straightToCamera(node: HTMLElement) {
		if (camera) node.querySelector('input')?.setAttribute('capture', 'environment');
	}
</script>

<span class="photo" {@attach straightToCamera}>
	<FileButton
		{onfiles}
		{label}
		{multiple}
		size={small ? 'sm' : undefined}
		{variant}
		{disabled}
		icon={camera ? 'image' : 'upload'}
		accept={camera ? 'image/*' : 'image/*,application/pdf'}
	/>
</span>

<style>
	.photo {
		display: contents;
	}
</style>
