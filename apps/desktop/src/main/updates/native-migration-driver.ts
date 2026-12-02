import type { UpdateDriver } from "./update-service"

interface Migration {
  check(): Promise<string | null>
  download(): Promise<void>
  percent(): number
  handoff(): Promise<void>
  cancel(): void
}

export function nativeMigrationDriver(migration: Migration, quit: () => void): UpdateDriver {
  return {
    check: () => migration.check(),
    async download(progress) {
      const timer = setInterval(() => progress(migration.percent()), 250)
      timer.unref()
      try {
        await migration.download()
        progress(100)
      } finally {
        clearInterval(timer)
      }
    },
    async install() {
      // Successful Linux handoff replaces this process with the verified AppImage.
      await migration.handoff()
      quit()
    },
    dispose: () => migration.cancel()
  }
}
