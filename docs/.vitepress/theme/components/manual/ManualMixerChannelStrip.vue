<script setup lang="ts">
import { useData } from "vitepress"
import { computed, shallowRef } from "vue"
import { formattedDb, type RouteTarget, type Send, type SendTap } from "./routing-path"

defineProps<{
  destinations: Record<RouteTarget, string>
  taps: Record<SendTap, string>
}>()

const output = defineModel<RouteTarget | null>("output", { required: true })
const send = defineModel<Send | null>("send", { required: true })
const gainDb = defineModel<number>("gainDb", { required: true })
const muted = defineModel<boolean>("muted", { required: true })
const pan = shallowRef(0)
const { localeIndex } = useData()
const zh = computed(() => localeIndex.value === "zh")

const destination = computed<RouteTarget | null>({
  get: () => send.value?.target ?? null,
  set(target) {
    if (!target) {
      send.value = null
    } else if (send.value) {
      send.value = { ...send.value, target }
    } else {
      send.value = { target, tap: "post", enabled: true, levelDb: -12 }
    }
  }
})

function updateSend(patch: Partial<Send>): void {
  if (send.value) send.value = { ...send.value, ...patch }
}

const tap = computed<SendTap>({
  get: () => send.value?.tap ?? "post",
  set: (tap) => updateSend({ tap })
})
const level = computed({
  get: () => send.value?.levelDb ?? -12,
  set: (levelDb: number) => updateSend({ levelDb })
})

const panLabel = computed(() => {
  if (!pan.value) return zh.value ? "居中" : "Center"
  const side = pan.value < 0 ? (zh.value ? "左" : "L") : zh.value ? "右" : "R"
  return `${side} ${Math.abs(pan.value)}`
})
const peaks = computed(() => {
  const peak = muted.value || gainDb.value <= -90 ? 0 : 0.65 * 10 ** (gainDb.value / 20)
  return [peak * (1 - Math.max(0, pan.value / 100)), peak * (1 + Math.min(0, pan.value / 100))]
})
</script>

<template>
  <div class="manual-mixer-strip">
    <div class="strip-send">
      <label>
        {{ zh ? "发送" : "Send" }}
        <select v-model="destination">
          <option :value="null">{{ zh ? "无发送" : "No send" }}</option>
          <option v-for="(name, target) in destinations" :key="target" :value="target">
            {{ name }}
          </option>
        </select>
      </label>
      <template v-if="send">
        <label>
          {{ zh ? "拾取点" : "Tap" }}
          <select v-model="tap">
            <option v-for="(name, position) in taps" :key="position" :value="position">
              {{ name }}
            </option>
          </select>
        </label>
        <label>
          <span>
            {{ zh ? "发送电平" : "Send level" }}
            <b aria-hidden="true">{{ formattedDb(level) }}</b>
          </span>
          <input
            v-model.number="level"
            type="range"
            min="-90"
            max="12"
            step="0.5"
            :disabled="!send.enabled"
            :aria-valuetext="formattedDb(level)"
          />
        </label>
        <div class="strip-controls">
          <button
            type="button"
            :aria-pressed="send.enabled"
            @click="updateSend({ enabled: !send.enabled })"
          >
            {{ zh ? "启用" : "Enable" }}
          </button>
          <button type="button" @click="send = null">{{ zh ? "删除" : "Remove" }}</button>
        </div>
      </template>
    </div>

    <label>
      {{ zh ? "输出" : "Output" }}
      <select v-model="output">
        <option :value="null">{{ zh ? "无输出" : "No output" }}</option>
        <option v-for="(name, target) in destinations" :key="target" :value="target">
          {{ name }}
        </option>
      </select>
    </label>
    <label>
      <span>{{ zh ? "声像" : "Pan" }} <b aria-hidden="true">{{ panLabel }}</b></span>
      <input
        v-model.number="pan"
        type="range"
        min="-100"
        max="100"
        step="1"
        :aria-valuetext="panLabel"
      />
    </label>
    <label>
      <span>
        {{ zh ? "音量" : "Volume" }}
        <b aria-hidden="true">{{ formattedDb(gainDb) }}</b>
      </span>
      <input
        v-model.number="gainDb"
        type="range"
        min="-90"
        max="12"
        step="0.5"
        :aria-valuetext="formattedDb(gainDb)"
      />
    </label>
    <div class="strip-controls">
      <button type="button" :aria-pressed="muted" @click="muted = !muted">
        {{ zh ? "静音" : "Mute" }}
      </button>
      <div class="strip-meters" aria-hidden="true">
        <i
          v-for="(peak, side) in peaks"
          :key="side"
          :style="{ width: Math.min(1, peak) * 100 + '%' }"
        />
      </div>
    </div>
  </div>
</template>

<style scoped>
.manual-mixer-strip,
.strip-send,
.manual-mixer-strip label,
.strip-meters {
  display: grid;
  gap: 0.25rem;
  min-width: 0;
}

.manual-mixer-strip {
  width: 100%;
  max-width: 17rem;
  gap: 0.55rem;
  color: #e1e5e5;
  color-scheme: dark;
  font-size: 0.72rem;
  line-height: 1.4;
  accent-color: var(--heron-cyan);
}

.strip-send {
  gap: 0.5rem;
  padding-bottom: 0.65rem;
  border-bottom: 1px solid #47494b;
  accent-color: var(--heron-warning);
}

.strip-controls,
.manual-mixer-strip label span {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 0.4rem;
}

.manual-mixer-strip b {
  color: #fff;
  font-family: var(--vp-font-family-mono);
  font-size: 0.68rem;
}

.manual-mixer-strip select,
.manual-mixer-strip button {
  min-width: 0;
  min-height: 1.8rem;
  padding: 0.2rem 0.3rem;
  border: 1px solid #55595b;
  border-radius: 4px;
  color: #fff;
  background: #34383a;
  font: inherit;
  cursor: pointer;
}

.manual-mixer-strip select {
  width: 100%;
  appearance: auto;
}

.manual-mixer-strip button,
.strip-meters {
  flex: 1;
}

.manual-mixer-strip button[aria-pressed="true"] {
  background: var(--heron-warning);
  color: #191909;
}

.manual-mixer-strip input {
  width: 100%;
  min-width: 0;
  margin: 0;
  appearance: auto;
  cursor: pointer;
}

.manual-mixer-strip input:disabled {
  opacity: 0.5;
  cursor: default;
}

.manual-mixer-strip :focus-visible {
  outline: 2px solid var(--heron-cyan);
  outline-offset: 2px;
}

.strip-meters i {
  height: 0.3rem;
  background: linear-gradient(90deg, var(--heron-meter) 65%, var(--heron-warning) 90%, #f66);
  background-size: 5rem;
}
</style>
