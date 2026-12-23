// What was looked up about the connected car, and the way to look again.
//
// A checkup does this by itself (docs/CODE_SIGNING.md says what is sent and to
// whom). This is where the answers can be seen with their sources, asked for
// again, or asked for the first time by somebody who turned that off.

import { useCallback, useEffect, useState } from "react";
import { api, describeError } from "../api/client";
import type { VpicHeld, ObdbStatus } from "../api/types";
import { ErrorBanner, Spinner } from "./primitives";

export function VinLookupPanel({ connected, vin }: { connected: boolean; vin: string }) {
  const [held, setHeld] = useState<VpicHeld | null>(null);
  const [signals, setSignals] = useState<ObdbStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);

  const load = useCallback(async () => {
    try {
      const { cached } = await api.vpicStatus();
      setHeld(cached);
      setSignals(cached?.decode ? await api.obdbStatus() : null);
      setError(null);
    } catch (e) {
      setError(describeError(e));
    }
  }, []);

  useEffect(() => {
    if (connected) void load();
  }, [connected, vin, load]);

  const lookUp = useCallback(async () => {
    setBusy(true);
    setError(null);
    setNote(null);
    try {
      await api.lookupVpic(true);
      try {
        const got = await api.fetchObdb(true);
        setNote(
          got.commands
            ? `${got.commands} questions this ${got.make_level ? "make" : "model"} may answer are ready to use.`
            : null,
        );
      } catch (e) {
        // OBDb having nothing for a model is an answer, and the car's own
        // name was still found.
        const { code, message } = describeError(e);
        if (code !== "not_found") throw e;
        setNote(message);
      }
      await load();
    } catch (e) {
      setError(describeError(e));
    } finally {
      setBusy(false);
    }
  }, [load]);

  if (!connected) return null;
  const d = held?.decode;

  return (
    <div className="vin-lookup" style={{ marginTop: 8 }}>
      {error && <ErrorBanner error={error} />}
      {d ? (
        <>
          <div>{[d.model_year, d.make, d.model].filter(Boolean).join(" ")}</div>
          <div className="faint">{[d.engine, d.fuel].filter(Boolean).join(" · ")}</div>
          {d.warning && <div className="faint">NHTSA noted: {d.warning}</div>}
          <div className="faint vin-small">
            From NHTSA, {new Date(held!.fetched_at).toLocaleDateString()}
            {signals?.kept && (
              <>
                {" · "}Extra readings from{" "}
                <a href={signals.source} target="_blank" rel="noreferrer">
                  OBDb&apos;s {signals.kept_repository ?? signals.repository} set
                </a>
                , CC BY-SA 4.0
              </>
            )}
          </div>
        </>
      ) : (
        <div className="faint">
          Not looked up yet. NHTSA can name the exact model from the VIN. It is sent without its last
          six digits, so it does not say which car this is.
        </div>
      )}
      {note && <div className="faint" role="status">{note}</div>}
      <button onClick={() => void lookUp()} disabled={busy}>
        {busy ? <Spinner label="Looking it up" /> : d ? "Look it up again" : "Look this car up"}
      </button>
    </div>
  );
}
