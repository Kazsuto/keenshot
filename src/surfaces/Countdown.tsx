import { useEffect, useState } from "react";
import { call, on } from "../commands";
import { Glass } from "../components/Glass";
import { t } from "../i18n";

/** The timer's countdown. A click cancels it; so do Escape and the timer's shortcut, which the core handles. */
export function Countdown() {
  const [left, setLeft] = useState(() => Number(new URLSearchParams(location.search).get("n")));

  useEffect(() => {
    const off = on("countdown:tick", setLeft);
    return () => void off.then((stop) => stop());
  }, []);

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="standard" className="size-full rounded-full">
        <button
          aria-label={t("countdown.cancel")}
          title={t("countdown.cancel")}
          onClick={() => call("timer_cancel")}
          className="grid size-full place-items-center rounded-full font-mono text-[44px] leading-none font-semibold tabular-nums"
        >
          {left}
        </button>
      </Glass>
    </div>
  );
}
