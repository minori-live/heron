import { mount, Scroll, signal, Text, View, windowSize } from "nsh"
import { Button } from "nsh/base"
import { titleBar, Window } from "nsh/desktop"
import {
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
  "The project has unsaved edits",
  "Save and continue",
  "Discard edits",
  "Keep for recovery",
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

function Action(props: { label: Message; press: () => void; primary?: boolean; launch?: boolean }) {
  return (
    <Button
      accessibilityLabel={t(props.label)}
      onPress={() => props.press()}
      style={{
        alignItems: "center",
        justifyContent: "center",
        minHeight: props.launch ? 44 : 34,
        paddingHorizontal: 14,
        borderWidth: 1,
        borderRadius: props.launch ? 9 : 6,
        borderColor: props.primary ? theme().action : theme().border,
        backgroundColor: props.primary ? theme().action : theme().raised
      }}
      hoverStyle={{
        borderColor: theme().accent,
        backgroundColor: props.primary ? theme().accent : theme().canvas
      }}
      focusVisibleStyle={{ borderColor: theme().midi }}
      activeStyle={{ opacity: 0.8 }}
    >
      <Text
        style={{
          fontWeight: 600,
          fontSize: props.launch ? 15 : 13,
          color: props.primary ? theme().actionText : theme().text
        }}
      >
        {t(props.label)}
      </Text>
    </Button>
  )
}

const narrow = () => windowSize().width < 850
const headline = () => Math.min(98, Math.max(36, windowSize().width * 0.074))

function Welcome() {
  return (
    <View style={{ flex: 1, minHeight: 0, overflow: "hidden" }}>
      <HeronPane workspace={handle()} kind="atmosphere" />
      <Scroll style={{ flex: 1 }}>
        <View
          style={{
            flexDirection: narrow() ? "column" : "row",
            minHeight: windowSize().height - 38,
            paddingHorizontal: narrow() ? 22 : windowSize().width * 0.056,
            paddingVertical: 36,
            alignItems: "center",
            justifyContent: "center",
            gap: narrow() ? 24 : 42
          }}
        >
          <View style={{ width: narrow() ? "100%" : "52%", maxWidth: 690, gap: 16 }}>
            <Text style={{ fontWeight: 700, fontSize: 12, color: theme().midi }}>
              {t("From sketch to stage.").toUpperCase()}
            </Text>
            <View>
              <Text
                style={{ fontWeight: 700, fontSize: headline(), lineHeight: headline() * 1.06 }}
              >
                {t("Make sound")}
              </Text>
              <Text
                style={{
                  fontWeight: 700,
                  fontSize: headline(),
                  lineHeight: headline() * 1.12,
                  fontStyle: "italic",
                  color: theme().accent
                }}
              >
                {t("your own.")}
              </Text>
            </View>
            <Text style={{ fontSize: 17, lineHeight: 27, maxWidth: 520, color: theme().muted }}>
              {t(
                "A free, open-source workspace for recording, arranging, and mixing music on Windows, macOS, and Linux."
              )}
            </Text>
          </View>
          <View
            style={{
              width: narrow() ? "100%" : "44%",
              maxWidth: narrow() ? 690 : 500,
              padding: narrow() ? 20 : 28,
              gap: 14,
              backgroundColor: theme().surface,
              borderRadius: 20,
              borderWidth: 1,
              borderColor: theme().border
            }}
          >
            <Text style={{ fontSize: 11, fontWeight: 700, color: theme().action }}>
              {t("Start here").toUpperCase()}
            </Text>
            <Text style={{ fontWeight: 700, fontSize: 26 }}>{t("New project")}</Text>
            <Text style={{ fontSize: 14, color: theme().muted }}>
              {t("Open an empty timeline and make the first sound.")}
            </Text>
            <Action primary launch label="New Studio" press={() => host.newStudio()} />
            <Action launch label="New Live" press={() => host.newLive()} />
            <View style={{ height: 1, backgroundColor: theme().border, marginVertical: 6 }} />
            <Text style={{ fontSize: 11, fontWeight: 700, color: theme().action }}>
              {t("Continue creating").toUpperCase()}
            </Text>
            <Action launch label="Open a project" press={() => host.openProject()} />
            <HeronPane workspace={handle()} kind="recent" />
          </View>
        </View>
      </Scroll>
    </View>
  )
}

function ConfirmClose() {
  return (
    <View
      style={{
        position: "absolute",
        left: 0,
        top: 0,
        width: "100%",
        height: "100%",
        padding: 16,
        alignItems: "center",
        justifyContent: "center",
        backgroundColor: "#000000aa"
      }}
    >
      <View
        disabled={screen().switching}
        style={{
          width: "100%",
          maxWidth: 460,
          gap: 16,
          padding: 22,
          borderRadius: 12,
          backgroundColor: theme().surface,
          borderWidth: 1,
          borderColor: theme().border
        }}
      >
        <Text style={{ fontSize: 20, fontWeight: 700 }}>{t("The project has unsaved edits")}</Text>
        <If when={screen().status}>
          <Text style={{ fontSize: 12, color: theme().warning }}>{screen().status}</Text>
        </If>
        <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 8 }}>
          <Action primary label="Save and continue" press={() => host.save()} />
          <Action label="Discard edits" press={() => host.discard()} />
          <Action label="Keep for recovery" press={() => host.recover()} />
          <Action label="Cancel" press={() => host.cancel()} />
        </View>
      </View>
    </View>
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
  return (
    <View style={{ flex: 1, minHeight: 0, overflow: "hidden" }}>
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
