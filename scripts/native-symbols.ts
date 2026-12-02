/// <reference types="node" />
import { cp, mkdir, readFile } from "node:fs/promises"
import { createRequire } from "node:module"
import { basename, join, resolve } from "node:path"
import { rustTarget } from "./rust-target.ts"
import { WORKSPACE_ROOT, captureCommand, runCommand, runTask } from "./task-process.ts"

const cli = createRequire(new URL("../apps/desktop/package.json", import.meta.url)).resolve(
  "@sentry/cli/bin/sentry-cli"
)
const programs = ["heron-native-desktop", "heron-vst3-probe", "heron-clap-probe"]

async function debugIds(path: string, needDebug = false) {
  const raw = await captureCommand(process.execPath, [cli, "debug-files", "check", "--json", path])
  const file = JSON.parse(raw) as { features?: string; variants?: { debug_id?: string }[] }
  const ids = file.variants
    ?.map((v) => v.debug_id)
    .filter((id): id is string => typeof id === "string")
  if (!ids?.length || (needDebug && !file.features?.split(", ").includes("debug")))
    throw new Error(`Missing debug information in ${path}`)
  return new Set(ids)
}

export async function stageNativeSymbols(
  target: string,
  profile: string,
  output: string,
  triples: readonly string[],
  stagedBinaries = join(WORKSPACE_ROOT, "target", profile)
) {
  for (const triple of triples) {
    const dest = join(output, triple)
    await mkdir(dest, { recursive: true })
    const dir = join(target, triple, profile)
    for (const program of programs) {
      const windows = triple.endsWith("-msvc")
      const mac = triple.endsWith("-darwin")
      const image = join(stagedBinaries, program + (windows ? ".exe" : ""))
      const symbol = join(
        dir,
        windows ? program.replaceAll("-", "_") + ".pdb" : mac ? program + ".dSYM" : program
      )
      const check = mac ? join(symbol, "Contents", "Resources", "DWARF", program) : symbol
      const ids = await debugIds(check, true)
      const shipped = await debugIds(image)
      if (!Array.from(ids).every((id) => shipped.has(id)))
        throw new Error(`Symbol IDs do not match the shipped ${program} for ${triple}`)
      await cp(symbol, join(dest, basename(symbol)), { recursive: true })
      if (windows) await cp(image, join(dest, basename(image)))
    }
  }
}

async function main() {
  if (!["stage", "upload"].includes(process.argv[2] ?? ""))
    throw new Error("Expected stage or upload")
  const version = (await readFile(join(WORKSPACE_ROOT, "VERSION"), "utf8")).trim()
  const output = join(WORKSPACE_ROOT, "release", "native-symbols", version)
  const triples =
    process.platform === "darwin"
      ? ["aarch64-apple-darwin", "x86_64-apple-darwin"]
      : [await rustTarget()]
  await stageNativeSymbols(
    resolve(WORKSPACE_ROOT, process.env.CARGO_TARGET_DIR ?? "target"),
    "release",
    output,
    triples
  )
  if (process.argv[2] === "upload") {
    const credentials = ["SENTRY_AUTH_TOKEN", "SENTRY_ORG", "SENTRY_PROJECT"].map(
      (name) => process.env[name]
    )
    if (credentials.every((v) => !v)) {
      console.log("Symbols staged. Sentry upload is unconfigured.")
      return
    }
    if (credentials.some((v) => !v))
      throw new Error("Sentry upload needs SENTRY_AUTH_TOKEN, SENTRY_ORG and SENTRY_PROJECT")
    await runCommand(process.execPath, [
      cli,
      "debug-files",
      "upload",
      "--include-sources",
      "--wait",
      output
    ])
  }
}
if (import.meta.main) await runTask(main)
