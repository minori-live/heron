export interface RoutingPathNode {
  id: string
  eyebrow: string
  label: string
}

export type RouteTarget = "output" | "reverb" | "music"
export type SendTap = "pre" | "post" | "post-pan"

export interface Send {
  target: RouteTarget
  tap: SendTap
  levelDb: number
  enabled: boolean
}

export function formattedDb(value: number): string {
  if (value <= -90) return "−∞ dB"
  const prefix = value > 0 ? "+" : value < 0 ? "−" : ""
  return `${prefix}${Math.abs(value).toFixed(1)} dB`
}
