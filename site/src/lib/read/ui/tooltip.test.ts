// @vitest-environment happy-dom
import { readFileSync } from 'node:fs';
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Picker from './Picker.svelte';
import ToolbarButton from './ToolbarButton.svelte';
import { TOOLTIP_DELAY } from './tooltip';

let shown: ReturnType<typeof mount> | undefined;

beforeEach(() => vi.useFakeTimers());

afterEach(() => {
	if (shown) unmount(shown);
	shown = undefined;
	vi.useRealTimers();
	document.body.innerHTML = '';
});

/** The toolbar's Back button where the Mac and web toolbars put it (its capsule 68 px in). */
function back(open = false): HTMLButtonElement {
	shown = mount(ToolbarButton, {
		target: document.body,
		props: { icon: 'chevron-left', label: 'Back (⌘[)', open, onclick: () => {} }
	});
	flushSync();
	const button = document.querySelector<HTMLButtonElement>('button[aria-label="Back (⌘[)"]')!;
	button.getBoundingClientRect = () => new DOMRect(68, 10, 36, 32);
	return button;
}

const pointer = (type: string, pointerType = 'mouse', x = 0, y = 0) =>
	new PointerEvent(type, { pointerType, clientX: x, clientY: y });

const tip = () => document.querySelector<HTMLElement>('.tooltip');

/** What takes a tooltip away, or stops a pending one from showing. */
const ends: [string, (button: HTMLElement) => void][] = [
	['the pointer leaving', (button) => button.dispatchEvent(pointer('pointerleave'))],
	['a press', (button) => button.dispatchEvent(pointer('pointerdown'))],
	['a cancelled pointer', (button) => button.dispatchEvent(pointer('pointercancel'))],
	['a key press', () => window.dispatchEvent(new KeyboardEvent('keydown', { key: '[', metaKey: true }))],
	['the window losing focus', () => window.dispatchEvent(new FocusEvent('blur'))],
	['the window resizing', () => window.dispatchEvent(new Event('resize'))]
];

/** The z-index `file` (under src/lib/read) gives `selector`. */
const layer = (file: string, selector: string) =>
	Number(
		new RegExp(`${selector}\\s*\\{[^}]*z-index:\\s*(\\d+)`).exec(
			readFileSync(`src/lib/read/${file}`, 'utf8')
		)?.[1]
	);

describe('toolbar tooltips', () => {
	it('leave the label to the page, not the browser', () => {
		const button = back();
		expect(button.hasAttribute('title')).toBe(false);
		expect(button.getAttribute('aria-label')).toBe('Back (⌘[)');
	});

	it('show under the button, wherever the pointer is', () => {
		const button = back();
		// Where the report's label sat: the plan grid, far from Back.
		button.dispatchEvent(pointer('pointerenter', 'mouse', 834, 512));
		vi.advanceTimersByTime(TOOLTIP_DELAY - 1);
		expect(tip()).toBeNull();
		vi.advanceTimersByTime(1);
		expect(tip()?.textContent).toBe('Back (⌘[)');
		expect(tip()?.getAttribute('aria-hidden')).toBe('true');
		// 4 px under the button, its left edge on the button's.
		expect(tip()?.style.left).toBe('68px');
		expect(tip()?.style.top).toBe('46px');
	});

	it.each(ends)('go on %s', (_, end) => {
		const button = back();
		button.dispatchEvent(pointer('pointerenter'));
		vi.advanceTimersByTime(TOOLTIP_DELAY);
		expect(tip()).not.toBeNull();
		end(button);
		expect(tip()).toBeNull();
	});

	it.each(ends)('never show after %s during the delay', (_, end) => {
		const button = back();
		button.dispatchEvent(pointer('pointerenter'));
		vi.advanceTimersByTime(TOOLTIP_DELAY / 2);
		end(button);
		vi.advanceTimersByTime(TOOLTIP_DELAY * 4);
		expect(tip()).toBeNull();
	});

	it('wait for a pointer, not a touch', () => {
		const button = back();
		button.dispatchEvent(pointer('pointerenter', 'touch'));
		vi.advanceTimersByTime(TOOLTIP_DELAY * 4);
		expect(tip()).toBeNull();
	});

	it('stay off a button whose menu is open', () => {
		const button = back(true);
		expect(button.getAttribute('aria-expanded')).toBe('true');
		button.dispatchEvent(pointer('pointerenter'));
		vi.advanceTimersByTime(TOOLTIP_DELAY * 4);
		expect(tip()).toBeNull();
	});

	it('stay off a picker whose menu is open', () => {
		shown = mount(Picker, {
			target: document.body,
			props: { text: 'John 3', label: 'Jump to a book or chapter (⌘J)', open: true }
		});
		flushSync();
		const button = document.querySelector<HTMLButtonElement>('button.picker')!;
		button.dispatchEvent(pointer('pointerenter'));
		vi.advanceTimersByTime(TOOLTIP_DELAY * 4);
		expect(tip()).toBeNull();
	});

	it('draw under open menus and sheets', () => {
		// A neighbouring control's tooltip, which shows under it where menus open.
		const tooltip = layer('read.css', '\\.tooltip');
		expect(tooltip).toBeLessThan(layer('ui/Popover.svelte', '\\.popover'));
		expect(tooltip).toBeLessThan(layer('ui/Sheet.svelte', '\\.layer'));
	});

	it('go with the button', () => {
		const button = back();
		button.dispatchEvent(pointer('pointerenter'));
		vi.advanceTimersByTime(TOOLTIP_DELAY);
		expect(tip()).not.toBeNull();
		unmount(shown!);
		shown = undefined;
		expect(tip()).toBeNull();
	});

	it('keep a picker described without title', () => {
		shown = mount(Picker, {
			target: document.body,
			props: { text: 'John 3', label: 'Jump to a book or chapter (⌘J)' }
		});
		flushSync();
		const button = document.querySelector<HTMLButtonElement>('button.picker')!;
		expect(button.hasAttribute('title')).toBe(false);
		const described = document.getElementById(button.getAttribute('aria-describedby')!);
		expect(described?.textContent).toBe('Jump to a book or chapter (⌘J)');
		expect(described?.hidden).toBe(true);
		button.dispatchEvent(pointer('pointerenter'));
		vi.advanceTimersByTime(TOOLTIP_DELAY);
		expect(tip()?.textContent).toBe('Jump to a book or chapter (⌘J)');
	});
});
