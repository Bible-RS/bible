import type { Action } from 'svelte/action';
import { place } from './float';

/** How long the pointer rests on a control before its tooltip shows (the Mac's `tooltip_delay`). */
export const TOOLTIP_DELAY = 350;
/** Room between a control and its tooltip (egui's tooltip gap). */
const GAP = 4;

/**
 * A toolbar control's tooltip (`<button use:tooltip={label}>`), drawn by the page under the
 * control once the pointer has rested on it, as the Mac app draws its own (egui anchors a tooltip
 * to its widget). It goes, or never shows, when the pointer leaves, presses or is cancelled, a key
 * is pressed, or the window loses focus or resizes. A touch shows none, and neither does a control
 * whose menu is open (`aria-expanded`).
 *
 * Not `title`: Safari and Chrome on macOS draw that tooltip wherever the pointer is when the
 * system's timer fires, for as long as the page still counts the control as hovered. A page that
 * hadn't yet seen the pointer leave Back put "Back (⌘[)" in the middle of Reading Plans.
 */
export const tooltip: Action<HTMLElement, string> = (node, initial) => {
	let text = initial;
	let timer: ReturnType<typeof setTimeout> | undefined;
	let tip: HTMLElement | null = null;

	function position() {
		if (!tip) return;
		const p = place(node.getBoundingClientRect(), tip.offsetWidth, tip.offsetHeight, 'bottom', 'start', GAP);
		tip.style.left = `${p.x}px`;
		tip.style.top = `${p.y}px`;
	}

	function show() {
		timer = undefined;
		if (!text || !node.isConnected || node.getAttribute('aria-expanded') === 'true') return hide();
		tip = document.createElement('div');
		tip.className = 'tooltip';
		// The control's own label already names it to assistive technology.
		tip.setAttribute('aria-hidden', 'true');
		tip.textContent = text;
		document.body.appendChild(tip);
		position();
	}

	function hide() {
		clearTimeout(timer);
		timer = undefined;
		tip?.remove();
		tip = null;
		removeEventListener('keydown', hide, true);
		removeEventListener('blur', hide);
		removeEventListener('resize', hide);
	}

	function enter(e: PointerEvent) {
		hide();
		if (e.pointerType === 'touch') return;
		timer = setTimeout(show, TOOLTIP_DELAY);
		// From the start of the delay, so these also stop a tooltip that hasn't shown yet.
		addEventListener('keydown', hide, true);
		addEventListener('blur', hide);
		addEventListener('resize', hide);
	}

	node.addEventListener('pointerenter', enter);
	node.addEventListener('pointerleave', hide);
	node.addEventListener('pointerdown', hide);
	node.addEventListener('pointercancel', hide);
	return {
		update(next) {
			text = next;
			if (!tip) return;
			if (!text) return hide();
			tip.textContent = text;
			position();
		},
		destroy() {
			hide();
			node.removeEventListener('pointerenter', enter);
			node.removeEventListener('pointerleave', hide);
			node.removeEventListener('pointerdown', hide);
			node.removeEventListener('pointercancel', hide);
		}
	};
};
