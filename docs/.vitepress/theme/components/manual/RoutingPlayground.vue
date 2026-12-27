<script setup lang="ts">
import { useData } from "vitepress"
import { computed, shallowRef } from "vue"
import ManualDemoFrame from "./ManualDemoFrame.vue"
import ManualMixerChannelStrip from "./ManualMixerChannelStrip.vue"
import RoutingPath from "./RoutingPath.vue"
import {
  formattedDb,
  type RouteTarget,
  type RoutingPathNode,
  type Send,
  type SendTap
} from "./routing-path"

type Locale = "en" | "zh"

interface RoutingCopy {
  eyebrow: string
  title: string
  description: string
  strip: string
  routeMap: string
  hint: string
  liveState: string
  mainRoute: string
  sendRoute: string
  noRoute: string
  noSend: string
  disabledSend: string
  source: string
  bus: string
  aux: string
  output: string
  finalControl: string
  audioTrack: string
  outputName: string
  masterName: string
  reverbName: string
  musicBusName: string
  directDetail: string
  busDetail: (bus: string, aux: string) => string
  sendDetail: (level: string, tap: string, target: string) => string
  mainFooter: (target: string) => string
  sendFooter: (level: string, tap: string, target: string) => string
  noSendFooter: string
  targetLabel: string
  tapLabel: string
  levelLabel: string
}

const copyByLocale: Record<Locale, RoutingCopy> = {
  en: {
    eyebrow: "Interactive mixer",
    title: "Trace a channel through the mixer",
    description:
      "Change the output or send destination to see where the signal goes. Compare pre-fader and post-fader sends as you move the volume fader.",
    strip: "Channel strip",
    routeMap: "Signal flow",
    hint: "This example simulates the levels. Your audio devices and project stay untouched.",
    liveState: "Live state",
    mainRoute: "Main route",
    sendRoute: "Send copy",
    noRoute: "No main destination",
    noSend: "Choose a destination to add a send.",
    disabledSend: "Send disabled — the route remains configured but creates no copy",
    source: "Track signal",
    bus: "Bus slot",
    aux: "Aux channel",
    output: "Output channel",
    finalControl: "Final control",
    audioTrack: "Audio 01",
    outputName: "Output 1–2",
    masterName: "Master",
    reverbName: "Reverb",
    musicBusName: "Music Bus",
    directDetail: "The channel targets Output 1–2 directly.",
    busDetail: (bus, aux) => `The channel enters ${bus}, which the ${aux} aux receives.`,
    sendDetail: (level, tap, target) => `${level} ${tap} copy to ${target}`,
    mainFooter: (target) => `The main signal goes to ${target}.`,
    sendFooter: (level, tap, target) => `A parallel ${level} ${tap} copy goes to ${target}.`,
    noSendFooter: "No parallel send copy is active.",
    targetLabel: "Target",
    tapLabel: "Tap",
    levelLabel: "Level"
  },
  zh: {
    eyebrow: "混音台交互示例",
    title: "跟踪通道信号的走向",
    description:
      "更改输出或发送目标，观察信号走向。试着移动音量推子，比较推子前和推子后发送的区别。",
    strip: "通道条",
    routeMap: "信号流向",
    hint: "示例使用模拟电平，不会访问音频设备或修改工程。",
    liveState: "实时状态",
    mainRoute: "主路由",
    sendRoute: "发送副本",
    noRoute: "没有主输出目标",
    noSend: "选择目标以添加发送。",
    disabledSend: "发送已禁用——路由配置仍保留，但不会创建副本",
    source: "轨道信号",
    bus: "总线槽位",
    aux: "辅助通道",
    output: "输出通道",
    finalControl: "最终控制",
    audioTrack: "音频 01",
    outputName: "输出 1–2",
    masterName: "主输出",
    reverbName: "混响",
    musicBusName: "音乐总线",
    directDetail: "通道直接以输出 1–2 为目标。",
    busDetail: (bus, aux) => `通道进入 ${bus}，再由${aux}辅助通道接收。`,
    sendDetail: (level, tap, target) => `以 ${level} 从${tap}复制到 ${target}`,
    mainFooter: (target) => `主信号送往 ${target}。`,
    sendFooter: (level, tap, target) => `一份 ${level} 的${tap}副本并行送往 ${target}。`,
    noSendFooter: "当前没有启用并行发送副本。",
    targetLabel: "目标",
    tapLabel: "拾取点",
    levelLabel: "电平"
  }
}

const { localeIndex } = useData()
const locale = computed<Locale>(() => (localeIndex.value === "zh" ? "zh" : "en"))
const copy = computed(() => copyByLocale[locale.value])
const mainTarget = shallowRef<RouteTarget | null>("output")
const send = shallowRef<Send | null>({ target: "reverb", enabled: true, tap: "post", levelDb: -12 })
const gainDb = shallowRef(-3)
const muted = shallowRef(false)

const taps = computed<Record<SendTap, string>>(() =>
  locale.value === "zh"
    ? { pre: "推子前", post: "推子后", "post-pan": "声像后" }
    : { pre: "Pre-fader", post: "Post-fader", "post-pan": "Post-pan" }
)
const buses = computed(() => ({
  reverb: { bus: "BUS 1", aux: copy.value.reverbName },
  music: { bus: "BUS 2", aux: copy.value.musicBusName }
}))
const destinations = computed<Record<RouteTarget, string>>(() => ({
  output: copy.value.outputName,
  reverb: `BUS 1 · ${copy.value.reverbName}`,
  music: `BUS 2 · ${copy.value.musicBusName}`
}))

function routeNodes(target: RouteTarget | null, prefix: string): readonly RoutingPathNode[] {
  const nodes: RoutingPathNode[] = [
    { id: `${prefix}-source`, eyebrow: copy.value.source, label: copy.value.audioTrack }
  ]
  if (!target) return nodes
  if (target !== "output") {
    const names = buses.value[target]
    nodes.push(
      { id: `${prefix}-bus`, eyebrow: copy.value.bus, label: names.bus },
      { id: `${prefix}-aux`, eyebrow: copy.value.aux, label: names.aux }
    )
  }
  nodes.push(
    { id: `${prefix}-output`, eyebrow: copy.value.output, label: copy.value.outputName },
    { id: `${prefix}-master`, eyebrow: copy.value.finalControl, label: copy.value.masterName }
  )
  return nodes
}

const mainNodes = computed(() => routeNodes(mainTarget.value, "main"))
const sendNodes = computed(() => routeNodes(send.value?.target ?? null, "send"))
const mainDetail = computed(() => {
  const target = mainTarget.value
  if (!target) return copy.value.noRoute
  if (target === "output") return copy.value.directDetail
  const { bus, aux } = buses.value[target]
  return copy.value.busDetail(bus, aux)
})
const sendDetail = computed(() => {
  if (!send.value) return copy.value.noSend
  if (!send.value.enabled) return copy.value.disabledSend
  const { levelDb, tap, target } = send.value
  return copy.value.sendDetail(formattedDb(levelDb), taps.value[tap], destinations.value[target])
})
const footerSummary = computed(() => {
  const main = mainTarget.value
    ? copy.value.mainFooter(destinations.value[mainTarget.value])
    : copy.value.noRoute
  if (!send.value?.enabled) return `${main} ${copy.value.noSendFooter}`
  const { levelDb, tap, target } = send.value
  return `${main} ${copy.value.sendFooter(formattedDb(levelDb), taps.value[tap], destinations.value[target])}`
})

function strength(db: number): number {
  return muted.value || db <= -90 ? 0 : Math.min(1, (db + 90) / 102)
}

const mainStrength = computed(() => (mainTarget.value ? strength(gainDb.value) : 0))
const sendStrength = computed(() => {
  if (!send.value?.enabled || send.value.levelDb <= -90) return 0
  const { levelDb, tap } = send.value
  if (tap === "pre") return strength(levelDb)
  return gainDb.value <= -90 ? 0 : strength(levelDb + gainDb.value)
})
</script>

<template>
  <ManualDemoFrame :eyebrow="copy.eyebrow" :title="copy.title" :description="copy.description">
    <div class="routing-playground__workbench">
      <section class="routing-playground__strip-bay" :aria-label="copy.strip">
        <header class="routing-playground__section-heading">
          <span>CH 01</span>
          <strong>{{ copy.strip }}</strong>
        </header>
        <ManualMixerChannelStrip
          v-model:output="mainTarget"
          v-model:send="send"
          v-model:gain-db="gainDb"
          v-model:muted="muted"
          :destinations="destinations"
          :taps="taps"
        />
        <p class="routing-playground__hint">{{ copy.hint }}</p>
      </section>

      <section class="routing-playground__map" :aria-label="copy.routeMap">
        <header class="routing-playground__section-heading">
          <span>GRAPH</span>
          <strong>{{ copy.routeMap }}</strong>
        </header>

        <div class="routing-playground__readout">
          <span>{{ copy.liveState }}</span>
          <dl>
            <div>
              <dt>{{ copy.targetLabel }}</dt>
              <dd>{{ mainTarget ? destinations[mainTarget] : copy.noRoute }}</dd>
            </div>
            <div>
              <dt>{{ copy.tapLabel }}</dt>
              <dd>{{ send ? taps[send.tap] : "—" }}</dd>
            </div>
            <div>
              <dt>{{ copy.levelLabel }}</dt>
              <dd>{{ send ? formattedDb(send.levelDb) : "—" }}</dd>
            </div>
          </dl>
        </div>

        <div class="routing-playground__paths">
          <RoutingPath
            :label="copy.mainRoute"
            :detail="mainDetail"
            :nodes="mainNodes"
            tone="main"
            :active="mainStrength > 0"
            :signal-strength="mainStrength"
          />
          <RoutingPath
            :label="copy.sendRoute"
            :detail="sendDetail"
            :nodes="sendNodes"
            tone="send"
            :active="sendStrength > 0"
            :signal-strength="sendStrength"
          />
        </div>
      </section>
    </div>

    <template #footer>
      <p class="routing-playground__summary" aria-live="polite">
        <span aria-hidden="true">→</span>{{ footerSummary }}
      </p>
    </template>
  </ManualDemoFrame>
</template>

<style scoped>
.routing-playground__workbench {
  display: grid;
  grid-template-columns: 186px minmax(0, 1fr);
  align-items: start;
  gap: 1rem;
}

.routing-playground__strip-bay,
.routing-playground__map {
  min-width: 0;
}

.routing-playground__strip-bay {
  display: grid;
  justify-items: center;
  padding: 0.75rem 0.75rem 0.9rem;
  border: 1px solid var(--vp-c-divider);
  border-radius: 8px;
  background:
    linear-gradient(135deg, color-mix(in srgb, var(--heron-cyan) 7%, transparent), transparent 38%),
    #242424;
  box-shadow:
    0 16px 32px rgb(0 0 0 / 20%),
    0 1px 0 rgb(255 255 255 / 5%) inset;
}

.routing-playground__section-heading {
  display: flex;
  width: 100%;
  align-items: center;
  justify-content: space-between;
  gap: 0.5rem;
  margin-bottom: 0.7rem;
  font-family: var(--vp-font-family-mono);
  line-height: 1.2;
}

.routing-playground__section-heading span {
  color: var(--heron-cyan);
  font-size: 0.56rem;
  font-weight: 750;
  letter-spacing: 0.1em;
}

.routing-playground__section-heading strong {
  color: var(--vp-c-text-2);
  font-size: 0.58rem;
  font-weight: 650;
}

.routing-playground__strip-bay .routing-playground__section-heading strong {
  color: #c9c9c9;
}

.routing-playground__hint {
  margin: 0.75rem 0 0;
  color: #a6a6a6;
  font-size: 0.62rem;
  line-height: 1.5;
}

.routing-playground__map {
  display: grid;
  gap: 0.75rem;
}

.routing-playground__readout {
  display: grid;
  gap: 0.55rem;
  padding: 0.75rem;
  border: 1px solid var(--vp-c-divider);
  border-radius: 7px;
  background: color-mix(in srgb, var(--vp-c-bg) 72%, transparent);
}

.routing-playground__readout > span {
  color: var(--vp-c-text-3);
  font-family: var(--vp-font-family-mono);
  font-size: 0.53rem;
  font-weight: 700;
  letter-spacing: 0.09em;
  text-transform: uppercase;
}

.routing-playground__readout dl {
  display: grid;
  grid-template-columns: 1.4fr 1fr 1fr;
  gap: 0.5rem;
  margin: 0;
}

.routing-playground__readout dl div {
  min-width: 0;
}

.routing-playground__readout dt,
.routing-playground__readout dd {
  min-width: 0;
  margin: 0;
  overflow: hidden;
  font-family: var(--vp-font-family-mono);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.routing-playground__readout dt {
  color: var(--vp-c-text-3);
  font-size: 0.5rem;
  letter-spacing: 0.05em;
  text-transform: uppercase;
}

.routing-playground__readout dd {
  margin-top: 0.25rem;
  color: var(--vp-c-text-1);
  font-size: 0.63rem;
  font-weight: 650;
}

.routing-playground__paths {
  display: grid;
  gap: 0.75rem;
}

.routing-playground__summary {
  display: flex;
  align-items: flex-start;
  gap: 0.65rem;
  margin: 0;
  color: var(--vp-c-text-2);
  font-size: 0.75rem;
  line-height: 1.55;
}

.routing-playground__summary span {
  flex: none;
  color: var(--heron-cyan);
  font-family: var(--vp-font-family-mono);
}

@media (max-width: 620px) {
  .routing-playground__workbench {
    grid-template-columns: 1fr;
  }

  .routing-playground__strip-bay {
    width: 100%;
  }

  .routing-playground__readout dl {
    grid-template-columns: 1fr;
  }
}
</style>
