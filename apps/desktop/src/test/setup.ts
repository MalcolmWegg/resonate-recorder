import '@testing-library/jest-dom/vitest';

if (typeof HTMLCanvasElement !== 'undefined') {
  HTMLCanvasElement.prototype.getContext = (() => ({
    fillStyle: '',
    fillRect: () => {},
    drawImage: () => {},
  })) as unknown as HTMLCanvasElement['getContext'];
}

// jsdom has no pointer events; without this a pressed key would carry no button number.
if (typeof window !== 'undefined' && !window.PointerEvent) {
  window.PointerEvent = class extends MouseEvent {} as unknown as typeof PointerEvent;
}

// A cart screen; jsdom would be 1024 wide.
if (typeof window !== 'undefined') window.innerWidth = 1600;
