# Native host and plug-in editor boundaries

The NSH application owns the platform event loop. The Rust desktop links the
embedded audio host directly and owns session lifetime, device selection and
typed command admission. The TSX view composes registered controls. Keep native
handles, document state and audio work inside Rust.

Use explicit generations for document, runtime and editor identity. Keep
control requests bounded. Parameter changes enter a bounded queue and the UI
reads telemetry snapshots at its own cadence. Keep the audio callback free of
blocking work, filesystem access, allocations and UI calls. See
[architecture](architecture.md) for graph publication and containment.

## Control and shutdown

Stop admitting work and settle outstanding operations before releasing their
owners. Keep UI drains active while editors and plug-in instances close.
Terminate the audio worker off the UI thread. Runtime thread settings take
effect on the next launch.

Control requests do not have a semantic deadline after they enter the embedded
runtime. Dropping a waiter cannot cancel actor or third-party plug-in work and
could otherwise report failure before a stateful command commits. Per-command
slow thresholds are diagnostic only: requests are counted and logged when they
cross the threshold while callers continue waiting for a terminal result.
User-visible long operations belong in background-operation UI with explicit
progress or cancellation when the underlying operation supports it.

Drain controller and editor operations in bounded turns on the NSH platform
thread. Service plug-in timers, ARA and platform wakeups on that thread.
Do not create a second application event loop or poll from the audio callback.

## Plug-in calls

VST3 results follow the called method's contract. False can decline a capability,
usage hint or layout request; NotImplemented is valid for specific optional
operations. Required lifecycle, complete state and DSP operations still need
successful postconditions, and unknown result codes remain operation failures.
Recognize the explicitly supported SDK-native and COM-compatible encodings;
keep host-originated validation, queue and temporary availability failures
separate from raw SDK results. [VST3 hosting contracts](vst3-hosting.md) owns the
method table, optional False-with-null allowance, mutation recovery and parameter
flush rules.

VST3 parameter changes reach the audio processor through its bounded parameter
queue and `IAudioProcessor::process`. Enqueue commits the parameter request;
`IEditController::setParamNormalized` only synchronizes the controller UI. A
subsequent controller failure is diagnostic and does not reject the committed
processor change or suppress a requested parameter flush. A real flush failure
retains its own failure outcome. This also applies to processor output parameters
mirrored into the controller. Ozone 11 Exciter exercises this distinction during
Plugin Analysis state cloning and parameter replay. See the
[VST3 controller contract](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IEditController.html).

Bus-arrangement refusal requires reading back the actual layout: a plug-in may
have changed its buses before returning False. Complete state refusal preserves
committed bytes and requires known-state recovery before the affected instance
can resume. Declined controller synchronization does not change whether component
state was accepted, and an existing nonempty controller state cannot silently be
discarded. A temporary control-thread processing pause produces a typed unavailable
block and permits later processing; it does not mark the instance permanently
failed. These rules retain the ownership and failure containment states in
[architecture](architecture.md#graph-publication-and-plug-in-containment).

Rejected plug-in construction retains the component handler until both the
processor and controller have finished termination and interface release. A
rejected handler detach can leave the callback installed, including when a
mono-only plug-in refuses the requested layout. Successful loads and failed
candidates share this teardown ownership, and the module remains loaded until
all plug-in interfaces have been released on every platform.

Concurrent loads of the same VST3 binary share one host context on the owning
UI thread. A factory can retain module-wide callbacks, including the Linux run
loop, so unloading an Analysis measurement clone must not invalidate callbacks
while its lab instance remains loaded. The weak context cache does not extend
the final module lifetime; context teardown still follows library teardown.

## Selected capability probes

Runtime capability probes use the full `{ format, artifactPath, nativeId }`
locator. Pass `--plugin-id <nativeId>` separately from the artifact path. Reject
invalid arguments and missing identities rather than selecting a sibling.
Enumerate metadata, then deep-inspect only the selected class and matching ARA
factory; do not instantiate unrelated classes or infer layouts from names.
Unselected catalog discovery retains full-artifact enumeration and output shape.

Cache capability results by complete locator and update only that descriptor.
Failure clears that selection's pending cache and marks it unavailable through
the existing load-error path; later preparation can retry. Sibling results remain
independent. Explicit rescan invalidates results. Probes establish capabilities
before loading but commit neither project state nor an audio graph.

## Editor windows and platform surfaces

Resolve an editor by instance and generation. Opening or focusing an editor
should leave the project window independent. Remove, Analysis close, runtime
replacement and shutdown explicitly close editors before unload. Reject late
open callbacks for closing or retired hosts.

The platform window supplies the parent surface. Attach the plug-in view on
the owning thread and route move, resize, hide, restore, focus, close and DPI
events through the native window lifecycle. Detach the plug-in before
unregistering callbacks and destroying the parent. Quarantine a resource when
detach ownership is unknown.

The NSH editor window registers the surface containing its mounted view.
On Windows this HWND anchors the host's separate plug-in popup. Never use
the hidden application root as the anchor. The hosting rectangle excludes
the toolbar and uses device pixels on Windows and X11, points on macOS.
Plug-in size requests arrive in logical units. The host adds the toolbar
and window decorations once. An open editor in Parameters mode owns no
plug-in view and still requires explicit close and unregistration.

A successful attachment alone cannot establish visible rendering. Capture the
visible desktop region, including separate native child surfaces. On Linux
verify the X11 or XWayland embedding path, keyboard focus and window teardown.
Check resize, close and reopen while audio is active.

Native-scaled editors keep mouse client coordinates through resize. Forced-size
coordinate remapping belongs only to platform-scaling fallback. Unchanged extent
or replacement child windows cannot retain stale transforms. Announced content
scale combines display DPI and host zoom, governing size, rendering and pointer
conversion together; later DPI events cannot overwrite it. Host owns accepted
physical extent; embedded editor applies queued logical resize at that scale.
Standalone/unannounced-scale windows retain system DPI behavior. Producer toolkit
patches and host attachment tests own their respective sides of this contract.

## CLAP candidate parameter baseline

Before saving an unpublished CLAP candidate's initial state/parameters, flush
queued values while the registry holds its sole processor lease. The owning main
thread deactivates, flushes and reactivates the instance. Prepared, active or
retiring graph leases prohibit this path. Do not render a candidate to establish
its baseline or introduce callback work.
