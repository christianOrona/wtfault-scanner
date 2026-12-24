import { useCallback, useEffect, useRef, useState } from "react";
import { api, describeError } from "./api/client";
import type {
  AdapterStatus, AgentStatus, CheckupIssue, Dtc, Health, IdentifyData, ModuleRecord, ToolResult,
} from "./api/types";
import { mechanicPrompt } from "./components/mechanicPrompt";
import { DesktopRail, DesktopDialog, PageHeading } from "./components/shell/DesktopShell";
import { Glyph } from "./components/Instruments";
import { ConnectDialog } from "./components/ConnectDialog";
import { CodesPane } from "./components/CodesPane";
import { LivePane } from "./components/LivePane";
import { VinLookupPanel } from "./components/VinLookupPanel";
import { AdapterPane } from "./components/AdapterPane";
import { RecorderPane } from "./components/RecorderPane";
import { SessionsPane } from "./components/SessionsPane";
import { GaragePane } from "./components/GaragePane";
import { useAsking } from "./hooks/useAsking";
import { InspectPane } from "./components/InspectPane";
import { AskPane, useConversation } from "./components/AskPane";
import { SettingsPane } from "./components/SettingsPane";
import { FeaturesPane } from "./components/FeaturesPane";
import { FullScanPane } from "./components/FullScanPane";
import { GuidedTestsPane } from "./components/GuidedTestsPane";
import { Splash, type BootStep } from "./components/Splash";
import { ProblemBanner } from "./components/ProblemReport";
import { UpdateBanner } from "./components/UpdateBanner";
import { BusyBar } from "./components/BusyBar";
import { ErrorBanner, FailedResult, Pill, Spinner, Warnings } from "./components/primitives";
import { useFlightRecorder } from "./hooks/useFlightRecorder";
import { useCheckup } from "./hooks/useCheckup";
import { Explain, ExplainToggle, useExplain } from "./explain";
import { useIsPhone } from "./hooks/useIsPhone";
import { useBackHandler } from "./hooks/useBackHandler";
import { Sheet } from "./components/phone";
import {
  AppBar, BottomNav, ConnectionSheet, ModuleSheet, MoreScreen, NotConnected, PhoneStrip,
  Segmented, phoneConnection, shortModuleName,
} from "./components/shell/PhoneShell";
import { PHONE_TITLE, destOf, type PhoneDest, type Tab } from "./components/shell/tabs";

/** What a scan after connecting is doing, and where its results appear. The
 *  desktop says "the list on the left"; a phone has no list on the left, so
 *  this is its wording. */
const WORKING_NOTE =
  "Sweeping both networks takes a minute or two. Most of what it finds is body and comfort " +
  "modules, which have to be asked one address at a time, so the list behind the module chip " +
  "at the top fills in as they answer.";

/**
 * The computer to open on: the engine's, which is the one with readings,
 * self-tests and codes. By address a brake module came first, and the quick
 * checks said "not offered on this vehicle".
 *
 * It is the one that gave the VIN when that is known. Otherwise the addresses
 * the emissions standard gives the engine, on 11-bit and 29-bit cars.
 */
function engineOf(modules: ModuleRecord[], gaveVin?: string | null): ModuleRecord | undefined {
  return modules.find((m) => m.address === gaveVin)
    ?? modules.find((m) => m.address === "7E8" || m.address === "18DAF110")
    ?? modules[0];
}

export default function App() {
  const [health, setHealth] = useState<Health | null>(null);
  const [adapter, setAdapter] = useState<AdapterStatus | null>(null);
  const [error, setError] = useState<{ code: string; message: string } | null>(null);
  const [booted, setBooted] = useState(false);
  /** True while the core is merely still starting, rather than actually absent. */
  const [suppressBootError, setSuppressBootError] = useState(true);

  const [identify, setIdentify] = useState<ToolResult<IdentifyData> | null>(null);
  const [modules, setModules] = useState<ModuleRecord[]>([]);
  const [scan, setScan] = useState<ToolResult<{ modules: ModuleRecord[] }> | null>(null);
  const [selectedModule, setSelectedModule] = useState<string | null>(null);

  const [moduleOpen,setModuleOpen]=useState(false);
  const [faultCount,setFaultCount]=useState<number|null>(null);
  useEffect(()=>setFaultCount(null),[selectedModule,adapter?.session_id]);
  const [tab, setTab] = useState<Tab>("inspect");
  const [agent, setAgent] = useState<AgentStatus | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [evidenceRef, setEvidenceRef] = useState<number | null>(null);
  /** True once the connect dialog has been dismissed to browse history. */
  const [browsing, setBrowsing] = useState(false);

  /* ---------- phone layout ----------
     `tab` stays the source of truth on both layouts. A phone only adds two
     things on top of it: whether the More list is showing (it is a screen of
     its own, not a tab), and which sheet is open. One sheet state, so two can
     never be open at once. */
  const phone = useIsPhone();
  const asking = useAsking(true);
  const [moreList, setMoreList] = useState(false);
  const [sheet, setSheet] = useState<null | "module" | "connection" | "issues">(null);
  /** The phone's one-line "working" strip, expanded to its full note. */
  const [workingOpen, setWorkingOpen] = useState(false);
  const closeSheet = useCallback(() => setSheet(null), []);
  /** Which half of Codes and of Live was looked at last, so the bottom bar
   *  goes back to it instead of resetting the segment every time. */
  const lastCodes = useRef<Tab>("codes");
  const lastLive = useRef<Tab>("live");
  useEffect(() => {
    if (tab === "codes" || tab === "fullscan") lastCodes.current = tab;
    if (tab === "live" || tab === "tests") lastLive.current = tab;
  }, [tab]);
  const goTab = useCallback((t: Tab) => {
    setTab(t);
    setMoreList(false);
  }, []);
  const [review,setReview]=useState<{module:string; session:string; id:number}|null>(null);
  useEffect(()=>{
    function request(event: Event) {
      const {module,session}=(event as CustomEvent).detail ?? {};
      if(!phone || !adapter?.connected || !session || adapter.session_id!==session ||
          !modules.some(m=>m.module_key===module && m.session_id===session))return;
      setSheet(null);
      setSelectedModule(module);
      setReview({module,session,id:Date.now()});
      goTab("codes");
    }
    window.addEventListener("wtfault-review", request);
    return ()=>window.removeEventListener("wtfault-review", request);
  },[adapter,phone,modules,goTab]);
  useEffect(()=>{
    if(!review)return;
    if(!adapter?.connected || adapter.session_id!==review.session || tab!=="codes" ||
      moreList || selectedModule!==review.module){setReview(null);return;}

  },[review,adapter?.connected,adapter?.session_id,tab,moreList,selectedModule]);
  const dest: PhoneDest = moreList ? "more" : destOf(tab);
  /** A screen reached from More, which gets a back arrow to the list. */
  const moreSub = !moreList && destOf(tab) === "more";
  const onNav = useCallback((d: PhoneDest) => {
    if (d === "check") goTab("inspect");
    else if (d === "codes") goTab(lastCodes.current);
    else if (d === "live") goTab(lastLive.current);
    else if (d === "ask") goTab("ask");
    else setMoreList(true);
  }, [goTab]);
  // Android Back, innermost first: an open sheet closes itself (Sheet does
  // that); a screen from More goes back to the list; any destination but Check
  // goes to Check; on Check nothing is held, so Back leaves the app as Android
  // expects. Back never disconnects and never throws anything away: the agent,
  // live and full-scan panes stay mounted through all of this. Declared in this
  // order so that, when both start at once (evidence opened from Check), the
  // More step is the one on top.
  useBackHandler(phone && dest !== "check", () => goTab("inspect"));
  useBackHandler(phone && moreSub, () => setMoreList(true));

  const { easy, loaded: explanationsLoaded } = useExplain();
  /** True once the core has answered at least once. Drives the splash. */
  const coreUp = booted && !!health;

  /** Boot work that has finished, by step id.
   *
   * Set when a request *settles*, not when it succeeds: a provider that is
   * misconfigured is a finished step with a bad answer, and a progress bar
   * that waits for it forever would be reporting the wrong thing. */
  const [bootDone, setBootDone] = useState<Record<string, boolean>>({});
  const finishBootStep = useCallback((id: string) => {
    setBootDone((d) => (d[id] ? d : { ...d, [id]: true }));
  }, []);
  const sessionId = adapter?.session_id ?? null;
  const recorder = useFlightRecorder(sessionId, true);

  const refresh = useCallback(async () => {
    try {
      const [h, a] = await Promise.all([api.health(), api.adapter()]);
      setHealth(h);
      setAdapter(a);
      setError(null);
      return a;
    } catch (e) {
      setError(describeError(e));
      setAdapter(null);
      return null;
    } finally {
      setBooted(true);
    }
  }, []);

  // On boot the core may already have a live session - the server outlives this
  // window, and starting the UI a second time must not look like an empty
  // truck. Adopt what is already there instead of re-scanning: a rescan costs
  // real adapter round trips, and the stored list is the same data.
  //
  // The core may also not be up yet. In the desktop app the window and the
  // server start together and the window usually wins the race; giving up on
  // the first refused connection would show "cannot reach the diagnostic core"
  // about a core that arrives a second later. So keep trying, and only report
  // it once it has actually failed for a while.
  useEffect(() => {
    let cancelled = false;
    let attempt = 0;

    const tick = async () => {
      if (cancelled) return;
      const a = await refresh();
      if (cancelled) return;

      if (!a) {
        attempt += 1;
        // Stay quiet for the first few seconds, then say what is wrong.
        setSuppressBootError(attempt < 8);
        setTimeout(() => void tick(), 1000);
        return;
      }
      setSuppressBootError(false);

      if (!a.connected) {
        // Nothing plugged in is a finished answer to "is there a session to
        // restore", not a step still running.
        finishBootStep("session");
        return;
      }
      try {
        const res = await api.modules();
        if (cancelled) return;
        setModules(res.modules);
        setSelectedModule((cur) => cur ?? engineOf(res.modules)?.module_key ?? null);
      } catch {
        /* No stored modules yet; Rescan is one click away in the header. */
      } finally {
        finishBootStep("session");
      }
    };

    void tick();
    return () => { cancelled = true; };
  }, [refresh, finishBootStep]);

  /** Re-read what the agent may have discovered while it worked. */
  const refreshAfterAgent = useCallback(async (engine?: string | null) => {
    const a = await refresh();
    if (!a?.connected) return;
    try {
      const res = await api.modules();
      setModules(res.modules);
      setSelectedModule((cur) => cur ?? engineOf(res.modules, engine)?.module_key ?? null);
    } catch {
      /* Nothing stored yet; the sidebar stays as it was. */
    }
  }, [refresh]);

  const refreshAgent = useCallback(() => {
    api
      .agentStatus()
      .then(setAgent)
      .catch(() => setAgent(null))
      .finally(() => finishBootStep("assistant"));
  }, [finishBootStep]);

  useEffect(() => { refreshAgent(); }, [refreshAgent]);

  // Poll only while connected: this keeps the header state and the traffic
  // counters honest without hammering an idle server.
  //
  // Faster while the car is mid-request, because that is when somebody is
  // watching the elapsed counter to decide whether anything is still alive, and
  // a number that moves in three-second jumps reads as a stalled one. The
  // server answers this poll without waiting for the request it is reporting
  // on, so the extra frequency costs nothing on the vehicle side.
  const working = !!adapter?.busy;
  useEffect(() => {
    if (!adapter?.connected) return;
    const every = working ? 1000 : 3000;
    const t = setInterval(() => { api.adapter().then(setAdapter).catch(() => {}); }, every);
    return () => clearInterval(t);
  }, [adapter?.connected, working]);

  /** The checkup the core runs on connecting. The car is its own until it
   *  ends, so the list of computers is asked for then and not before: asked
   *  earlier, that question waits behind the sweep with everything after it. */
  const checkup = useCheckup(!!adapter?.connected, sessionId, (run) => {
    void refreshAfterAgent(run.identify?.data?.reported_by);
  });
  const startCheckup = checkup.start;
  const runInitialScan = useCallback(async () => {
    await refresh();
    await startCheckup();
  }, [refresh, startCheckup]);
  // What the checkup read about the car itself, for the screens that name it.
  const checkedIdentity = checkup.run?.identify;
  useEffect(() => {
    if (checkedIdentity) setIdentify(checkedIdentity);
  }, [checkedIdentity?.timestamp]);
  const checking = !!checkup.run?.running;

  async function rescan() {
    setBusy("Scanning for modules");
    try {
      const res = await api.scanModules();
      setScan(res);
      const found = res.data?.modules ?? [];
      setModules(found);
      if (!found.some((m) => m.module_key === selectedModule)) {
        setSelectedModule(found[0]?.module_key ?? null);
      }
    } catch (e) {
      setError(describeError(e));
    } finally {
      setBusy(null);
    }
  }

  async function disconnect() {
    setBusy("Disconnecting");
    try {
      await api.disconnect();
    } catch (e) {
      setError(describeError(e));
    }
    setIdentify(null);
    setScan(null);
    setModules([]);
    setSelectedModule(null);
    setBusy(null);
    await refresh();
  }

  /** Jump from any value or failure to the adapter exchange behind it. */
  const showEvidence = useCallback((ref: number) => {
    setEvidenceRef(ref);
    setTab("recorder");
    // On a phone the recorder is More > Flight recorder, opened with its back
    // arrow, and the evidence link may have been pressed inside a sheet.
    setMoreList(false);
    setSheet(null);
  }, []);

  const connected = !!adapter?.connected;
  const vin = identify?.data?.vin ?? adapter?.vehicle?.vin ?? null;
  /** How the car is named in text sent on the person's behalf. */
  const vehicleName = (() => {
    const known = checkup.run?.name ?? adapter?.vehicle_name;
    if (known?.looked_up) return known.text;
    const d = identify?.data?.vin_decoded;
    const words = [d?.model_year, d?.manufacturer].filter(Boolean).join(" ");
    return words || null;
  })();
  /** A conversation for Ask to start: "Ask your mechanic" on the Codes screen. */
  const conversation = useConversation(connected);
  const [askSeed, setAskSeed] = useState<{ id: number; text: string } | null>(null);
  const askMechanic = useCallback((text: string) => {
    setAskSeed({ id: Date.now(), text });
    goTab("ask");
  }, [goTab]);
  /** The same question from the checkup, about one problem it found. */
  const askAboutIssue = useCallback((i: CheckupIssue) => {
    askMechanic(mechanicPrompt([{
      code: i.code,
      status: i.standing === "pending" ? "pending" : "confirmed",
      module: i.module,
      description: i.title,
      failure_type: i.failure_type,
      region: i.region,
      part: i.part,
    } as Dtc], { vehicle: vehicleName }));
  }, [askMechanic, vehicleName]);
  const vinDecoded = identify?.data?.vin_decoded;

  /** What the splash reports, in the order it actually happens.
   *
   * Every one of these is a request this component really makes on boot. The
   * temptation with a splash is to invent plausible-sounding stages and
   * animate through them on a timer, which looks identical whether the app is
   * starting normally or hung — and is therefore worth nothing at exactly the
   * moment somebody needs it. */
  const bootSteps: BootStep[] = [
    { id: "core", label: "Starting the diagnostic core", done: coreUp },
    { id: "explanations", label: "Loading the plain-language catalogue", done: explanationsLoaded },
    { id: "assistant", label: "Checking the assistant", done: !!bootDone.assistant },
    { id: "session", label: "Restoring the last session", done: !!bootDone.session },
  ];

  /* ---------- phone: what the app bar, strips and sheets show ---------- */
  const selected = modules.find((m) => m.module_key === selectedModule);
  /** BusyBar is up (the server has been busy for a second or more), so the
   *  phone's own "working" strip would only repeat it. */
  const serverBusyShown = !!adapter?.busy && adapter.busy.seconds >= 1;
  const degraded = adapter?.state.state === "degraded";
  const warningCount = (identify?.warnings.length ?? 0) + (scan?.warnings.length ?? 0);
  const failureCount =
    (error ? 1 : 0) + (identify?.success === false ? 1 : 0) + (scan?.success === false ? 1 : 0);
  /** True only while the module list is actually being filled in, not while
   *  some other step (disconnecting) is busy. */
  const scanningModules = checking || busy === "Scanning for modules";
  const hasIssues = connected && (failureCount > 0 || warningCount > 0 || degraded);
  // A sheet whose reason has gone closes for good, rather than staying "open"
  // underneath and popping up by itself when the reason comes back.
  useEffect(() => {
    if (!connected && sheet === "module") setSheet(null);
    if (!hasIssues && sheet === "issues") setSheet(null);
  }, [connected, hasIssues, sheet]);
  /** "2 warnings · adapter degraded": what the issues sheet holds, in a line. */
  const issueSummary = [
    failureCount ? `${failureCount} ${failureCount === 1 ? "error" : "errors"}` : null,
    warningCount ? `${warningCount} ${warningCount === 1 ? "warning" : "warnings"}` : null,
    degraded ? "adapter degraded" : null,
  ].filter(Boolean).join(" · ");
  /** The sweep explanation, only while the app's own scan is what is running
   *  (not while disconnecting, say). */
  const scanNote = busy === "Scanning for modules" ? WORKING_NOTE : undefined;
  const showModuleChip =
    phone && connected && !moreList && (tab === "inspect" || tab === "codes" || tab === "live");
  /** Whether a tab's pane is the one on screen. On a phone the More list
   *  covers whichever tab was last open, without unmounting anything. */
  // Without a car, for a photo or a video.
  const askOffline = (
    <AskPane
      agent={agent}
      connected={false}
      conversation={conversation}
      onEvidence={showEvidence}
      onOpenSettings={() => goTab("settings")}
    />
  );
  const shown = (t: Tab) => tab === t && !(phone && moreList);

  /** The errors and warnings from connecting. One block on the desktop; on a
   *  phone the same block, in a sheet behind a one-line summary. */
  const issues = connected && (
    <>
      <ErrorBanner error={error} />
      {degraded && (
        <div className="banner serious">
          <span className="b-code">adapter_degraded</span>
          <span>
            The adapter is working; the vehicle is not answering. Check the key is on
            and the adapter is seated. Reads will fail with vehicle_not_responding until
            it does.
          </span>
        </div>
      )}
      {identify && !identify.success && <FailedResult result={identify} onEvidence={showEvidence} />}
      {identify && <Warnings warnings={identify.warnings} />}
      {scan && !scan.success && <FailedResult result={scan} onEvidence={showEvidence} />}
      {scan && <Warnings warnings={scan.warnings} />}
    </>
  );

  return (
    <>
    <Splash
      ready={coreUp}
      stalled={!coreUp && !suppressBootError}
      steps={bootSteps}
      version={health?.build_version}
    />
    <div className="app" data-screen={moreList?"more":tab}>
      <UpdateBanner coreUp={coreUp} />
      {/* The checkup shows its own progress on its own screen. Everywhere else
          this strip is the only sign that the car is being asked. */}
      {!(checking && shown("inspect")) && <BusyBar busy={adapter?.busy} phoneNote={scanNote} />}
      <ProblemBanner coreUp={coreUp} />
      {/* The phone's app bar. It is placed first by CSS order, above the
          strips, because it takes the status-bar inset. */}
      {phone && (
        <AppBar
          screen={moreList?"more":tab}
          title={moreList ? "More" : PHONE_TITLE[tab]}
          onBack={moreSub ? () => setMoreList(true) : undefined}
          moduleChip={
            showModuleChip
              ? {
                  label:
                    shortModuleName(selected) ??
                    (scanningModules ? "Scanning" : modules.length ? "Pick a module" : "No modules"),
                  onOpen: () => setSheet("module"),
                }
              : null
          }
          connection={phoneConnection(connected, adapter?.state)}
          noModel={!!bootDone.assistant && !agent?.ready}
          onConnection={() => setSheet("connection")}
        />
      )}
      {!phone && (
      <>
      <DesktopRail active={tab} connected={connected} pick={goTab} version={health?.build_version} count={faultCount} asking={asking}/>
      <div className="topbar desktop-bar">
        <button className="desk-vehicle" disabled={!connected} onClick={()=>setModuleOpen(true)} title={vin??"Vehicle and modules"}>
          <span className="desk-icon"><Glyph name="car"/></span>
          <span><strong>{vehicleName||[adapter?.vehicle?.year,adapter?.vehicle?.make,adapter?.vehicle?.model].filter(Boolean).join(" ")||(connected?"Connected vehicle":"Offline")}</strong>
          <small>{adapter?.descriptor??"Browse saved records"}</small></span>
          {connected && <Glyph name="down" size={16}/>}
        </button>
        {connected && <button className="desk-module" aria-label="Choose module" onClick={()=>setModuleOpen(true)} title={selected?.module_key}>
          <Glyph name="chip" size={19}/><span>{shortModuleName(selected)||"Choose module"}</span><Glyph name="down" size={16}/>
        </button>}
        <span className="spacer"/>
        {adapter && <Pill state={adapter.state} />}
        {/* Two separate things, and the old header only showed one.
            The green light meant "the adapter is talking to the car" and was
            being read as "the AI is working". They fail independently: an
            adapter can be perfect with no model configured, and a model can be
            ready with nothing plugged in. */}
        <span
          className="pill"
          title={
            agent?.ready
              ? `Assistant ready: ${agent.provider?.label ?? "model"} (${agent.provider?.model ?? "?"})`
              : "The assistant needs an AI model. Settings > Model providers."
          }
        >
          <span className={`dot ${agent?.ready ? "ready" : "failed"}`} />
          {agent?.ready ? "assistant" : "AI not set up"}
        </span>
        {busy && <Spinner label={busy} />}
        <ExplainToggle />
        {/* Dismissing the connect dialog to read history must not strand the
            user with no way back to a vehicle. */}
        {!connected && browsing && (
          <button className="primary" onClick={() => setBrowsing(false)}>
            Connect to a vehicle
          </button>
        )}
        {connected && (
          <>
            <button onClick={() => void rescan()} disabled={!!busy} title="Rescan modules" aria-label="Rescan modules"><Glyph name="refresh" size={18}/></button>
            <button className="danger" onClick={() => void disconnect()} disabled={!!busy}>
              <Glyph name="link" size={17}/> Disconnect
            </button>
          </>
        )}
      </div>
      </>
      )}

      <div className="body">
        {connected && !phone && moduleOpen && (
          <DesktopDialog title="Vehicle and modules" close={()=>setModuleOpen(false)}>
          <div className="desk-modules">
            <div className="section">
              <h2>{easy ? "Computers in your car" : "Modules"} ({modules.length})</h2>
              <Explain kind="concept" id="module_picker" />
              {/* Split by bus, because a flat list of thirty-six is a wall.
                  A 2019 F-250 answers with seven engine-side modules and
                  twenty-nine body ones, and the two groups can be asked
                  completely different questions — so a list that mixes them
                  invites somebody to open a door module and wonder why there
                  is no engine data in it. */}
              {(() => {
                const engine = modules.filter((m) => m.answers_obd2 !== false);
                const body = modules.filter((m) => m.answers_obd2 === false);
                const item = (m: ModuleRecord) => {
                  const identity = m.identity;
                  const showIdentityInfo = identity && (
                    identity.spare_part_number ||
                    identity.system_supplier ||
                    identity.hardware_number ||
                    identity.supplier_software_version
                  );

                  // Build the secondary info string if any fields are present
                  let identityInfo = "";
                  if (showIdentityInfo) {
                    const parts = [];
                    if (identity.spare_part_number) parts.push(`part ${identity.spare_part_number}`);
                    if (identity.system_supplier) parts.push(identity.system_supplier);
                    if (identity.hardware_number) parts.push(`hw ${identity.hardware_number}`);
                    if (identity.supplier_software_version) parts.push(`sw ${identity.supplier_software_version}`);
                    identityInfo = parts.join(" · ");
                  }

                  return (
                    <button
                      key={m.id}
                      className="list-item"
                      aria-selected={m.module_key === selectedModule}
                      onClick={() => {setSelectedModule(m.module_key);setModuleOpen(false)}}
                    >
                      <span
                        className="li-title"
                        title={
                          identity?.system_name && identity.system_name === m.name
                            ? "Name reported by the module itself (UDS F197)"
                            : undefined
                        }
                      >
                        {m.name ?? `Module at ${m.address}`}
                      </span>
                      <span className="li-sub">{m.module_key} - {m.address}</span>
                      {showIdentityInfo && (
                        <span className="li-sub">{identityInfo}</span>
                      )}
                    </button>
                  );
                };
                return (
                  <>
                    <div className="list">{engine.map(item)}</div>
                    {body.length > 0 && (
                      <>
                        <h3 className="list-group">
                          {easy ? "Body and comfort" : "Secondary bus"} ({body.length})
                        </h3>
                        <p className="list-note">
                          Doors, seats, lighting and the dash. These hold most of what can be
                          configured, and they do not report engine sensors or emissions data —
                          so Live data and Readiness have nothing to show for them.
                        </p>
                        <div className="list">{body.map(item)}</div>
                      </>
                    )}
                    {!modules.length && !busy && (
                      <span className="faint">No modules found. Try Rescan.</span>
                    )}
                  </>
                );
              })()}
            </div>

            {vinDecoded && (
              <div className="section">
                <h2>Vehicle</h2>
                <div className="card" style={{ fontSize: 12 }}>
                  <div className="mono">{vinDecoded.vin}</div>
                  <div className="faint" style={{ marginTop: 6 }}>
                    {vinDecoded.manufacturer ?? "manufacturer not decoded"}
                    <br />
                    {vinDecoded.region ?? "region not decoded"}
                    <br />
                    model year {vinDecoded.model_year ?? "unknown"}
                  </div>
                  {!vinDecoded.check_digit_valid && (
                    <div className="banner serious" style={{ marginTop: 8, marginBottom: 0 }}>
                      <span className="b-code">check digit</span>
                      <span>This VIN fails its own SAE check digit.</span>
                    </div>
                  )}
                  <VinLookupPanel connected={connected} vin={vinDecoded.vin} />
                </div>
              </div>
            )}
          </div>
        </DesktopDialog>
        )}

        <div className="main">
          {!phone && !["live","inspect","codes"].includes(tab) && <PageHeading tab={tab}/>}
          {!connected ? (
            phone ? (
              // Offline on a phone: the bottom bar stays, so Sessions and App
              // settings are reachable without a car, and the screens that need
              // one say so with a way to connect instead of being missing.
              !booted ? null
              : error ? (
                <div className="pane">
                  {!suppressBootError && <ErrorBanner error={error} />}
                  {suppressBootError && <Spinner label="Starting the diagnostic core" />}
                </div>
              )
              : moreList ? <MoreScreen connected={false} onPick={goTab} asking={asking} />
              : tab === "sessions" ? <SessionsPane health={health} />
              : tab === "garage" ? <GaragePane />
              : tab === "settings" ? <SettingsPane onChanged={refreshAgent} health={health} />
              : tab === "ask" ? askOffline
              : (
                <NotConnected
                  dest={dest}
                  onConnect={() => setBrowsing(false)}
                  onBrowse={() => goTab("sessions")}
                />
              )
            ) : (
            <div className="pane">
              {!suppressBootError && <ErrorBanner error={error} />}
              {suppressBootError && error && <Spinner label="Starting the diagnostic core" />}
              {booted && !error && (tab==="garage"?<GaragePane/>:tab==="settings"?<SettingsPane onChanged={refreshAgent} health={health}/>:tab==="ask"?askOffline:<SessionsPane health={health}/>) }
            </div>
            )
          ) : (
            <>
              {!phone && hasIssues && (
                // Bounded: a connect that produced a wall of warnings must not
                // push the pane it is warning about off the screen.
                <div style={{ padding: "12px 16px 0", maxHeight: "40%", overflowY: "auto", flex: "0 0 auto" }}>
                  {issues}
                </div>
              )}
              {/* On a phone even a bounded block took half the screen, so it is
                  one line that says what is in it, and the whole of it is one
                  tap away. Nothing in it is dropped. */}
              {phone && hasIssues && (
                <PhoneStrip
                  tone={failureCount || degraded ? "serious" : "caution"}
                  onClick={() => setSheet("issues")}
                >
                  {issueSummary}
                </PhoneStrip>
              )}

              {/* Work in progress, where the person is actually looking.

                  The spinner for this lives in the title bar, which is a fine
                  place for a status light and a poor one for the only sign
                  that a scan is running. Somebody who has just connected sees
                  a tab strip, a sidebar reading "computers in your car (0)",
                  and a blank pane, and reasonably concludes nothing is
                  happening. It is. */}
              {busy && !phone && (
                <div style={{ padding: "12px 16px 0", flex: "0 0 auto" }}>
                  <div className="banner info">
                    <span className="b-code">working</span>
                    <span>
                      <strong>{busy}.</strong> Sweeping both networks takes a minute or two.
                      Most of what it finds is body and comfort modules, which have to be
                      asked one address at a time — the module menu fills in as they
                      answer.
                    </span>
                  </div>
                </div>
              )}

              {/* The same, on a phone, in one line. When BusyBar is up it
                  carries this note itself, so there is only ever one strip. */}
              {busy && phone && !serverBusyShown && (
                <>
                  <PhoneStrip
                    tone="info"
                    spin
                    expanded={workingOpen}
                    onClick={scanNote ? () => setWorkingOpen((o) => !o) : undefined}
                  >
                    <strong>{busy}…</strong>
                    {scanNote && " the module chip fills in as they answer"}
                  </PhoneStrip>
                  {workingOpen && scanNote && <div className="phone-strip-detail">{scanNote}</div>}
                </>
              )}

              {phone && !moreList && dest === "codes" && (
                <Segmented
                  label="Which codes"
                  value={tab === "fullscan" ? "fullscan" : "codes"}
                  onChange={goTab}
                  options={[
                    { id: "codes", label: "This module" },
                    { id: "fullscan", label: "Whole car" },
                  ]}
                />
              )}
              {phone && !moreList && dest === "live" && (
                <Segmented
                  label="Which live view"
                  value={tab === "tests" ? "tests" : "live"}
                  onChange={goTab}
                  options={[
                    { id: "live", label: "Live data" },
                    { id: "tests", label: "Guided tests" },
                  ]}
                />
              )}
              {phone && moreList && <MoreScreen connected onPick={goTab} asking={asking} />}

              {/* The two agent panes stay mounted and are hidden when
                  inactive, unlike every other tab.

                  An inspection runs for minutes. Unmounting on a tab switch
                  threw away the running state and the finished report, while
                  the request carried on in the background with nobody left to
                  receive it — so looking at the Codes tab mid-scan silently
                  lost the scan. The instrument panes below are cheap to
                  rebuild and hold nothing worth keeping, so they still unmount;
                  these two do not. */}
              <div className="tab-panel" hidden={!shown("inspect")}>
                <InspectPane
                  checkup={checkup}
                  onAskIssue={askAboutIssue}
                  onNavigate={goTab}
                  onCount={setFaultCount}
                  canRead={selected?.answers_obd2!==false}
                  agent={agent}
                  connected={connected}
                  sessionId={sessionId}
                  vin={vin}
                  descriptor={adapter?.descriptor ?? null}
                  moduleKey={selectedModule}
                  onEvidence={showEvidence}
                  onOpenSettings={() => goTab("settings")}
                  onFinished={() => void refreshAfterAgent()}
                />
              </div>
              {/* Live data stays mounted for the same reason the agent panes do,
                  and it is a worse bug here: the websocket subscription lives
                  in the component, so switching tabs mid-capture tore down the
                  socket and silently ended the stream. Coming back showed an
                  idle pane with no explanation, and the history was gone. */}
              <div className="tab-panel" hidden={!shown("live")}>
                <LivePane
                  moduleKey={selectedModule}
                  // Whether this module answers OBD-II at all. A body module does
                  // not, and offering it a picker of engine sensors produces an
                  // empty screen that reads as a fault in the app.
                  answersObd2={
                    modules.find((m) => m.module_key === selectedModule)?.answers_obd2 !== false
                  }
                  onEvidence={showEvidence}
                  vin={vin}
                />
              </div>
              <div className="tab-panel" hidden={!shown("ask")}>
                <AskPane
                  agent={agent}
                  connected={connected}
                  conversation={conversation}
                  onEvidence={showEvidence}
                  onOpenSettings={() => goTab("settings")}
                  onFinished={() => void refreshAfterAgent()}
                  car={vin}
                  seed={askSeed}
                />
              </div>
              {shown("settings") && <SettingsPane onChanged={refreshAgent} health={health} />}
              {shown("codes") && (
                <CodesPane
                  onWholeCar={() => goTab("fullscan")}
                  computers={modules.length}
                  onCount={setFaultCount}
                  key={JSON.stringify([adapter?.session_id,selectedModule,review?.id])}
                  fromCar={!!review && review.module===selectedModule && review.session===adapter?.session_id}
                  moduleKey={selectedModule}
                  onEvidence={showEvidence}
                  onAskMechanic={askMechanic}
                  vehicle={vehicleName}
                />
              )}
              {/* A full scan takes two minutes or more and its result lives in
                  the pane. Unmounted, a look at another tab threw the result
                  away while the scan ran on, and came back to "Nothing scanned
                  yet" beside a button that would start a second one. Seen on a
                  2023 Odyssey, where it was pressed again. */}
              <div className="tab-panel" hidden={!shown("fullscan")}>
                <FullScanPane
                  connected={connected}
                  active={shown("fullscan")}
                  onReadCodes={(moduleKey) => {
                    setSelectedModule(moduleKey);
                    goTab("codes");
                  }}
                />
              </div>
              {shown("tests") && <GuidedTestsPane connected={connected} onEvidence={showEvidence} />}
              {shown("features") && <FeaturesPane connected={connected} />}
              {shown("adapter") && <AdapterPane adapter={adapter} />}
              {shown("recorder") && (
                <RecorderPane
                  events={recorder.events}
                  live={recorder.live}
                  socket={recorder.socket}
                  recovering={recorder.recovering}
                  highlight={evidenceRef}
                  onHighlightShown={() => setEvidenceRef(null)}
                />
              )}
              {shown("garage") && <GaragePane />}
              {shown("sessions") && <SessionsPane health={health} />}
            </>
          )}
        </div>
      </div>

      {phone && <BottomNav active={dest} onSelect={onNav} asking={asking} />}

      {/* The phone's sheets. Desktop shows the same things in the sidebar, the
          header and the block above the panes. */}
      {phone && (
        <>
          <ModuleSheet
            open={sheet === "module" && connected}
            onClose={closeSheet}
            modules={modules}
            selected={selectedModule}
            onSelect={setSelectedModule}
            scanning={scanningModules}
            onRescan={() => void rescan()}
          />
          <ConnectionSheet
            open={sheet === "connection"}
            onClose={closeSheet}
            connected={connected}
            adapter={adapter}
            agent={agent}
            vin={vin}
            vinDecoded={vinDecoded}
            busy={busy}
            onRescan={() => void rescan()}
            onDisconnect={() => void disconnect()}
            onConnect={() => setBrowsing(false)}
            onOpenSettings={() => goTab("settings")}
          />
          <Sheet
            open={sheet === "issues" && !!hasIssues}
            onClose={closeSheet}
            title={issueSummary || "Problems"}
            tall
          >
            {issues}
          </Sheet>
        </>
      )}

      {booted && !connected && !browsing && (
        <ConnectDialog
          health={health}
          onConnected={() => {
            setBrowsing(false);
            // Somebody who connected from Sessions or App settings came to look
            // at the car; the screens that need one keep their place.
            if (moreList || destOf(tab) === "more") goTab("inspect");
            void runInitialScan();
          }}
          onDismiss={() => {
            setBrowsing(true);
            // The phone's button says "Browse past scans", so it goes there.
            goTab("sessions");
          }}
          onAsk={() => {
            setBrowsing(true);
            goTab("ask");
          }}
          // Android Back closes the dialog and stays where it was.
          onBack={() => setBrowsing(true)}
        />
      )}
    </div>
    </>
  );
}
