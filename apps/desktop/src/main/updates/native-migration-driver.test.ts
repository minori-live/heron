import { describe, expect, it, vi } from "vitest"
import { nativeMigrationDriver } from "./native-migration-driver"
import { UpdateService } from "./update-service"

function bridge() {
  const calls: string[] = []
  const native = {
    check: vi.fn(async () => "1.0.0"),
    download: vi.fn(async () => {}),
    percent: () => 0,
    handoff: vi.fn(async () => {
      calls.push("verified-handoff")
    }),
    cancel: vi.fn()
  }
  const prepare = vi.fn(async () => {
    calls.push("shutdown")
    return true
  })
  const project = vi.fn(() => false)
  const quit = vi.fn(() => calls.push("quit"))
  const service = new UpdateService({
    currentVersion: "1.0.0",
    channel: "latest",
    targetHost: "native",
    driver: nativeMigrationDriver(native, quit),
    prepareInstall: prepare,
    hasProject: project,
    isIdle: async () => true,
    publish: () => {}
  })
  return { service, native, prepare, project, quit, calls }
}

describe("transition release handoff", () => {
  it("checks and downloads normally, then opens only the verified installer after explicit idle shutdown", async () => {
    const { service, native, project, calls, quit } = bridge()
    await service.tick()
    await service.tick()
    expect(service.snapshot()).toMatchObject({
      phase: "ready",
      targetHost: "native",
      progress: 100
    })
    expect(calls).toEqual([])
    project.mockReturnValue(true)
    expect(service.command("install", "blocked")).toMatchObject({
      accepted: false,
      reason: "project-open"
    })
    project.mockReturnValue(false)
    expect(service.command("install", "confirmed").accepted).toBe(true)
    await vi.waitFor(() => expect(quit).toHaveBeenCalledOnce())
    expect(calls).toEqual(["shutdown", "verified-handoff", "quit"])
    service.dispose()
    expect(native.cancel).toHaveBeenCalledOnce()
  })
  it.each(["shutdown", "handoff"])("keeps the old host when %s fails", async (failure) => {
    const { service, native, prepare, quit } = bridge()
    if (failure === "shutdown") prepare.mockResolvedValue(false)
    if (failure === "handoff") native.handoff.mockRejectedValue(new Error("handoff failed"))
    await service.tick()
    await service.tick()
    service.command("install", "confirmed")
    await vi.waitFor(() => expect(service.snapshot().phase).toBe("quarantined"))
    expect(quit).not.toHaveBeenCalled()
    if (failure === "shutdown") expect(native.handoff).not.toHaveBeenCalled()
    service.dispose()
  })
})
