import { useEffect, useState } from "react";

/**
 * The width below which the app lays itself out for a phone: a bottom
 * navigation bar, one column, sheets instead of side panels.
 *
 * Decided by width, not by platform. A desktop window dragged narrow gets the
 * phone layout too, which is the easiest way to check it without a phone, and
 * an Android tablet wide enough for the desktop layout keeps it.
 */
export const PHONE_QUERY = "(max-width: 760px)";

export function isPhoneNow(): boolean {
  return typeof window !== "undefined" && !!window.matchMedia?.(PHONE_QUERY).matches;
}

export function useIsPhone(): boolean {
  const [phone, setPhone] = useState(isPhoneNow);
  useEffect(() => {
    const mq = window.matchMedia?.(PHONE_QUERY);
    if (!mq) return;
    const on = () => setPhone(mq.matches);
    on();
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, []);
  return phone;
}
