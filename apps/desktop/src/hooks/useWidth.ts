import { useEffect, useRef, useState, type RefObject } from 'react';

/**
 * How wide the element is, in the pixels its content is laid out in. Not a container query:
 * WebKitGTK compares those with the unzoomed width as soon as UI SCALE is not 100 %.
 */
export function useWidth<T extends HTMLElement>(): [RefObject<T>, number] {
  const ref = useRef<T>(null);
  const [width, setWidth] = useState(Number.POSITIVE_INFINITY);

  useEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === 'undefined') return undefined;
    const measure = () => setWidth(el.clientWidth);
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  return [ref, width];
}
