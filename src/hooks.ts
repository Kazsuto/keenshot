// Effects several surfaces share.
import { useEffect } from "react";
import { type Events, on } from "./commands";

/** Follows an event of the core while the component is mounted. */
export function useOn<K extends keyof Events>(name: K, handler: (payload: Events[K]) => void) {
  useEffect(() => {
    const off = on(name, handler);
    return () => void off.then((stop) => stop());
  }, []);
}

/** Runs `then` once, `ms` after `value` became set; a new value starts the wait again. */
export function useAfter(value: unknown, ms: number, then: () => void) {
  useEffect(() => {
    if (!value) return;
    const timer = setTimeout(then, ms);
    return () => clearTimeout(timer);
  }, [value]);
}
