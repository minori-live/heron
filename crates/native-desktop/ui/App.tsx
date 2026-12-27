import {
  colorScheme,
  createAnimatedValue,
  effect,
  mount,
  reduceMotion,
  Scroll,
  signal,
  Text,
  View,
  windowSize
} from "nsh"
import { Button } from "nsh/base"
import { titleBar, Window } from "nsh/desktop"
import {
  HeronAlert,
  HeronDialogAction,
  HeronFrame,
  HeronPane,
  HeronSession,
  StudioPane,
  type Colors,
  type HeronSessionRef,
  type ScreenState
} from "heron"

const messages = [
  "From sketch to stage.",
  "Make sound",
  "your own.",
  "A free, open-source workspace for recording, arranging, and mixing music on Windows, macOS, and Linux.",
  "Start here",
  "New project",
  "Open an empty timeline and make the first sound.",
  "New Studio",
  "New Live",
  "Continue creating",
  "Open a project",
  "Unsaved project",
  "Save project before closing?",
  "Save changes to {name}?",
  "Closing without saving keeps the last saved archive unchanged.",
  "Save",
  "Don't save",
  "Cancel"
] as const
type Message = (typeof messages)[number]

// One workspace per mounted desktop. Keep these accessors stable when a
// document changes so opening settings doesn't recreate the audio host.
const colors = signal<Colors>()
const labels = signal<string[]>([])
const state = signal<ScreenState>()
const theme = () => colors()!
const screen = () => state()!
const handle = () => screen().workspace
const t = (key: Message) => labels()[messages.indexOf(key)] ?? key
let host: HeronSessionRef

function TitleBar() {
  return (
    <View
      style={{
        height: 38,
        flexShrink: 0,
        flexDirection: "row",
        alignItems: "center",
        gap: 6,
        paddingLeft: Math.max(titleBar().left, 9),
        paddingRight: titleBar().right,
        backgroundColor: theme().surface,
        borderBottomWidth: 1,
        borderColor: theme().border
      }}
    >
      <HeronPane workspace={handle()} kind="logo" />
      <Text style={{ fontSize: 11, fontWeight: 700, color: theme().action }}>Heron</Text>
      <If when={screen().menu}>
        <HeronPane workspace={handle()} kind="menu" />
      </If>
      <View
        desktop={{ windowDrag: true }}
        style={{
          flex: 1,
          minWidth: 0,
          height: "100%",
          justifyContent: "center",
          alignItems: "center"
        }}
      >
        <Text style={{ textOverflow: "ellipsis", fontSize: 10, color: theme().muted }}>
          {screen().title}
        </Text>
      </View>
      <HeronPane workspace={handle()} kind="windowControls" />
    </View>
  )
}

// Same interaction timing as the host's motion::fast.
const feedback = () => ({
  transitionProperty: "background-color, border-color, color, opacity, box-shadow, transform",
  transitionDuration: reduceMotion() ? 0 : 120,
  transitionTimingFunction: "cubic-bezier(0.2, 0, 0, 1)" as const
})

function shadow(size: "md" | "lg") {
  const dark = colorScheme() === "dark"
  const far = dark ? "#00000099" : "#1e243c3d"
  const near = dark ? "#00000052" : "#1e243c1a"
  return size === "md"
    ? `0 14px 30px -14px ${far}, 0 2px 6px -2px ${near}`
    : `0 32px 58px -22px ${far}, 0 4px 13px -3px ${near}`
}

function LaunchAction(props: { label: Message; press: () => void; primary?: boolean }) {
  const ink = () => (props.primary ? theme().emphasisText : theme().text)
  return (
    <Button
      class="group"
      accessibilityLabel={t(props.label)}
      onPress={() => props.press()}
      style={{
        ...feedback(),
        cursor: "pointer",
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "space-between",
        gap: 10,
        minHeight: 56,
        paddingHorizontal: 20,
        borderWidth: 1,
        borderRadius: 28,
        borderColor: props.primary ? theme().text : theme().border,
        boxShadow: props.primary ? shadow("md") : "none",
        backgroundColor: props.primary ? theme().text : theme().raised
      }}
      hoverStyle={{
        borderColor: theme().accent,
        backgroundColor: props.primary ? theme().emphasisHover : theme().surface,
        transform: [{ translateY: reduceMotion() ? 0 : -1 }]
      }}
      focusVisibleStyle={{ outlineWidth: 2, outlineColor: theme().accent, outlineOffset: 2 }}
      activeStyle={{ opacity: 0.82, boxShadow: "none", transform: [{ translateY: 0 }] }}
    >
      <Text style={{ fontWeight: 700, fontSize: 16, color: ink() }}>{t(props.label)}</Text>
      <Text
        class={
          reduceMotion()
            ? ""
            : "group-hover:translate-x-[3px] group-focus-visible:translate-x-[3px]"
        }
        style={{ ...feedback(), fontSize: 20, color: ink() }}
      >
        →
      </Text>
    </Button>
  )
}

const compact = () => windowSize().width <= 560
const narrow = () => windowSize().width <= 900
const pad = () => (compact() ? 20 : Math.min(76, Math.max(34, windowSize().width * 0.055)))
const gap = () => (compact() ? 28 : narrow() ? 42 : Math.min(96, windowSize().width * 0.06))
const headline = () =>
  compact() ? Math.min(60, windowSize().width * 0.15) : Math.min(96, windowSize().width * 0.076)
const cardWidth = () => Math.max(330, (windowSize().width - 2 * pad() - gap()) * 0.4)
const kicker = () => ({
  fontSize: 12,
  fontWeight: 700 as const,
  letterSpacing: 1,
  color: theme().accent
})

function Welcome() {
  return (
    <View style={{ flex: 1, minHeight: 0, overflow: "hidden" }}>
      <HeronPane workspace={handle()} kind="atmosphere" />
      <Scroll style={{ flex: 1 }}>
        <View
          style={{
            flexDirection: narrow() ? "column" : "row",
            minHeight: windowSize().height - 38,
            paddingHorizontal: pad(),
            paddingVertical: compact() ? 26 : pad(),
            alignItems: narrow() ? "flex-start" : "stretch",
            gap: gap()
          }}
        >
          <View
            style={{
              width: narrow() ? "100%" : windowSize().width - 2 * pad() - gap() - cardWidth(),
              justifyContent: "space-between"
            }}
          >
            <View style={{ flexDirection: "row", alignItems: "center", gap: 10 }}>
              <HeronPane workspace={handle()} kind="welcomeLogo" />
              <Text style={{ fontSize: 16, fontWeight: 700, color: theme().muted }}>Heron</Text>
            </View>
            <View
              style={{
                marginTop: compact() ? 56 : Math.max(54, Math.min(124, windowSize().height * 0.1)),
                marginBottom: compact()
                  ? 130
                  : narrow()
                    ? 160
                    : Math.max(130, Math.min(230, windowSize().height * 0.21))
              }}
            >
              <Text style={kicker()}>{t("From sketch to stage.").toUpperCase()}</Text>
              <View style={{ marginTop: 18, marginBottom: 22 }}>
                <Text
                  style={{
                    fontWeight: 800,
                    fontSize: headline(),
                    lineHeight: headline(),
                    letterSpacing: -headline() * 0.045
                  }}
                >
                  {t("Make sound")}
                </Text>
                <Text
                  style={{
                    fontWeight: 800,
                    fontSize: headline(),
                    lineHeight: headline(),
                    letterSpacing: -headline() * 0.045,
                    fontStyle: "italic",
                    color: theme().highlight
                  }}
                >
                  {t("your own.")}
                </Text>
              </View>
              <Text
                style={{
                  fontSize: compact() ? 14 : 16,
                  lineHeight: 25,
                  maxWidth: 560,
                  color: theme().muted
                }}
              >
                {t(
                  "A free, open-source workspace for recording, arranging, and mixing music on Windows, macOS, and Linux."
                )}
              </Text>
            </View>
          </View>
          <View
            style={{
              width: narrow() ? "100%" : cardWidth(),
              maxWidth: narrow() ? 620 : 900,
              alignSelf: narrow() ? "flex-end" : "center",
              paddingVertical: Math.min(38, Math.max(22, windowSize().width * 0.03)),
              paddingHorizontal: compact()
                ? 18
                : Math.min(38, Math.max(22, windowSize().width * 0.03)),
              backgroundColor: colorScheme() === "dark" ? "#1d2029d1" : "#ffffffcc",
              boxShadow: shadow("lg"),
              borderRadius: compact() ? 16 : 22,
              borderWidth: 1,
              borderColor: theme().border
            }}
          >
            <View style={{ flexDirection: "row", alignItems: "center", gap: 10 }}>
              <View
                style={{
                  width: 24,
                  height: 24,
                  borderRadius: 12,
                  borderWidth: 1,
                  borderColor: theme().border,
                  alignItems: "center",
                  justifyContent: "center"
                }}
              >
                <Text style={{ color: theme().accent, fontSize: 17 }}>+</Text>
              </View>
              <Text style={kicker()}>{t("Start here").toUpperCase()}</Text>
            </View>
            <Text
              style={{
                marginTop: 26,
                marginBottom: 9,
                fontWeight: 800,
                fontSize: Math.min(38, Math.max(24, windowSize().width * 0.03)),
                letterSpacing: -1.2
              }}
            >
              {t("New project")}
            </Text>
            <Text style={{ fontSize: 14, lineHeight: 22, color: theme().muted, marginBottom: 28 }}>
              {t("Open an empty timeline and make the first sound.")}
            </Text>
            <View style={{ gap: 10 }}>
              <LaunchAction primary label="New Studio" press={() => host.newStudio()} />
              <LaunchAction label="New Live" press={() => host.newLive()} />
            </View>
            <View style={{ height: 1, backgroundColor: theme().border, marginVertical: 30 }} />
            <View
              style={{
                flexDirection: "row",
                alignItems: "center",
                justifyContent: "space-between",
                gap: 16,
                flexWrap: "wrap",
                marginBottom: 16
              }}
            >
              <Text style={kicker()}>{t("Continue creating").toUpperCase()}</Text>
              <Button
                accessibilityLabel={t("Open a project")}
                onPress={() => host.openProject()}
                style={{
                  ...feedback(),
                  cursor: "pointer",
                  minHeight: 32,
                  justifyContent: "center",
                  borderRadius: 4
                }}
                hoverStyle={{ opacity: 0.82 }}
                activeStyle={{ opacity: 0.65 }}
                focusVisibleStyle={{
                  outlineWidth: 2,
                  outlineColor: theme().accent,
                  outlineOffset: 2
                }}
              >
                <Text style={{ fontWeight: 700, fontSize: 12, color: theme().accent }}>
                  {t("Open a project")}
                </Text>
              </Button>
            </View>
            <HeronPane workspace={handle()} kind="recent" />
          </View>
        </View>
      </Scroll>
    </View>
  )
}

function ConfirmClose() {
  return (
    <HeronAlert
      eyebrow={t("Unsaved project")}
      title={t("Save project before closing?")}
      description={t("Save changes to {name}?").replace("{name}", () =>
        screen().title.replace(/ •$/, "")
      )}
      detail={t("Closing without saving keeps the last saved archive unchanged.")}
      busy={screen().switching}
      onCancel={() => host.cancel()}
    >
      <View disabled={screen().switching} style={{ gap: 12 }}>
        <If when={screen().status}>
          <Text style={{ fontSize: 14, color: theme().warning }}>{screen().status}</Text>
        </If>
        <View
          style={{ flexDirection: "row", flexWrap: "wrap", justifyContent: "flex-end", gap: 12 }}
        >
          <HeronDialogAction tone="primary" label={t("Save")} onPress={() => host.save()} />
          <HeronDialogAction
            tone="secondary"
            label={t("Don't save")}
            onPress={() => host.discard()}
          />
          <HeronDialogAction tone="secondary" label={t("Cancel")} onPress={() => host.cancel()} />
        </View>
      </View>
    </HeronAlert>
  )
}

function Studio() {
  return (
    <View style={{ flex: 1, minHeight: 0, overflow: "hidden" }}>
      <HeronPane workspace={handle()} kind="transport" />
      <View style={{ flex: 1, minHeight: 0, flexDirection: "row", overflow: "hidden" }}>
        <If when={screen().inspector}>
          <StudioPane workspace={handle()} part="inspector" />
        </If>
        <StudioPane workspace={handle()} part="center">
          <StudioPane workspace={handle()} part="timeline" />
          <If when={screen().dock}>
            <StudioPane workspace={handle()} part="dock">
              <If when={screen().dock === "mixer"}>
                <StudioPane workspace={handle()} part="mixer" />
              </If>
              <If when={screen().dock === "pianoRoll"}>
                <StudioPane workspace={handle()} part="pianoRoll" />
              </If>
            </StudioPane>
          </If>
        </StudioPane>
        <If when={screen().sidebar}>
          <StudioPane workspace={handle()} part="sidebar">
            <If when={screen().sidebar === "media"}>
              <StudioPane workspace={handle()} part="media" />
            </If>
            <If when={screen().sidebar === "notes"}>
              <StudioPane workspace={handle()} part="notes" />
            </If>
          </StudioPane>
        </If>
      </View>
    </View>
  )
}

function Workspace() {
  const active = () => screen().page === "studio" || screen().page === "live"
  // Keep the workspace host and the settings subscriptions mounted. Changes
  // to title, selection or telemetry must not restart the route transition.
  const opacity = createAnimatedValue(1)
  const y = createAnimatedValue(0)
  let current = screen().page
  effect(() => {
    const page = screen().page
    const reduced = reduceMotion()
    if (page !== current && !reduced) {
      opacity.set(0.72)
      y.set(3)
      void opacity.timing(1, { duration: 90, easing: "linear" })
      void y.timing(0, { duration: 110, easing: [0.2, 0.8, 0.2, 1] })
    } else if (reduced) {
      opacity.set(1)
      y.set(0)
    }
    current = page
  })
  return (
    <View
      style={{ flex: 1, minHeight: 0, overflow: "hidden", opacity, transform: [{ translateY: y }] }}
    >
      <If when={screen().page === "setup"}>
        <HeronPane workspace={handle()} kind="setup" />
      </If>
      <If when={screen().page === "welcome"}>
        <Welcome />
      </If>
      <If when={screen().page === "studio"}>
        <Studio />
      </If>
      <If when={screen().page === "live"}>
        <HeronPane workspace={handle()} kind="live" />
      </If>
      <If when={active()}>
        <HeronPane workspace={handle()} kind="status" />
      </If>
      {/* This pane subscribes to device and update events even while hidden. */}
      <HeronPane workspace={handle()} kind="settings" />
      <If when={screen().page === "projectSettings"}>
        <HeronPane workspace={handle()} kind="projectSettings" />
      </If>
      <If when={!active() && screen().status && !screen().confirming}>
        <Text
          style={{
            fontSize: 12,
            color: theme().warning,
            paddingHorizontal: 14,
            paddingVertical: 4
          }}
        >
          {screen().status}
        </Text>
      </If>
    </View>
  )
}

function App() {
  const ready = () => !!state() && !!colors()
  return (
    <HeronFrame>
      <View
        style={{ flex: 1, minHeight: 0, overflow: "hidden" }}
        disabled={state()?.blocked ?? false}
      >
        <If when={ready()}>
          <TitleBar />
        </If>
        <HeronSession
          ref={(value) => {
            host = value
          }}
          labels={[...messages]}
          onNavigate={(e) => state.set(e.value)}
          onAppearance={(e) => colors.set(e.value)}
          onLabels={(e) => labels.set(e.value)}
        />
        <If when={ready()}>
          <Workspace />
        </If>
      </View>
      <If when={ready()}>
        <HeronPane workspace={handle()} kind="tour" />
        <HeronPane workspace={handle()} kind="help" />
        <If when={screen().confirming}>
          <ConfirmClose />
        </If>
      </If>
    </HeronFrame>
  )
}

// Own the window explicitly. The native plug-in pump is independent of
// this window's lifetime and must first release the active document.
mount(() => (
  <Window
    id="workspace"
    title="Heron"
    defaultSize={{ width: 1120, height: 740 }}
    titleBar={{ style: "hidden", height: 38 }}
    closeOnPress={false}
    onClosePress={() => host.requestQuit()}
  >
    <App />
  </Window>
))
