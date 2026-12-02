/// <reference types="node" />
import { spawn } from "node:child_process"
import { mkdtemp, mkdir, rm } from "node:fs/promises"
import { createServer } from "node:http"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { setTimeout } from "node:timers/promises"
import { gunzipSync } from "node:zlib"
import { WORKSPACE_ROOT, captureCommand, cargoExecutable, runTask } from "./task-process.ts"

async function testExecutable() {
  const lines = await captureCommand(cargoExecutable(), [
    "test",
    "--locked",
    "--no-run",
    "--message-format=json",
    "-p",
    "heron-native-desktop"
  ])
  for (const line of lines.trim().split("\n")) {
    const artifact = JSON.parse(line) as {
      reason?: string
      target?: { name?: string }
      executable?: string
    }
    if (
      artifact.reason === "compiler-artifact" &&
      artifact.target?.name === "heron-native-desktop" &&
      artifact.executable
    )
      return artifact.executable
  }
  throw new Error("Native desktop test executable is missing")
}

async function child(executable: string, env: NodeJS.ProcessEnv, crash: boolean) {
  const exit = await new Promise<{
    code: number | null
    signal: NodeJS.Signals | null
    output: string
  }>((resolve, reject) => {
    const process = spawn(
      executable,
      ["--ignored", "--exact", "diagnostics::tests::crash_child", "--nocapture"],
      { env, windowsHide: true, stdio: ["ignore", "pipe", "pipe"] }
    )
    let output = ""
    process.stdout.on("data", (d: Buffer) => {
      output += d.toString()
    })
    process.stderr.on("data", (d: Buffer) => {
      output += d.toString()
    })
    const timer = globalThis.setTimeout(() => {
      process.kill()
      reject(new Error("Diagnostic test child timed out"))
    }, 40_000)
    process.once("error", reject)
    process.once("close", (code, signal) => {
      clearTimeout(timer)
      resolve({ code, signal, output })
    })
  })
  if (!exit.output.includes("HERON_TEST_SDK_READY") || (crash ? exit.code === 0 : exit.code !== 0))
    throw new Error(
      `Unexpected diagnostic child outcome (${exit.code ?? exit.signal}): ${exit.output}`
    )
}

async function main() {
  const bin = resolve(
    process.argv[2] ??
      join(
        WORKSPACE_ROOT,
        "target/native-diagnostics-test/install",
        process.platform === "darwin" ? "Heron Native.app/Contents/MacOS" : "bin"
      )
  )
  const executable = await testExecutable()
  const root = await mkdtemp(join(tmpdir(), "heron-local-incident-"))
  let received = 0
  let invalid = ""
  const ingest = createServer((req, res) => {
    const chunks: Buffer[] = []
    req.on("data", (chunk: Buffer) => chunks.push(chunk))
    req.on("end", () => {
      try {
        const raw = Buffer.concat(chunks)
        const body =
          req.headers["content-encoding"] === "gzip" || (raw[0] === 0x1f && raw[1] === 0x8b)
            ? gunzipSync(raw)
            : raw
        if (
          req.method !== "POST" ||
          !req.url?.startsWith("/api/42/") ||
          !body.includes(Buffer.from("MDMP"))
        )
          throw new Error("Expected a local minidump attachment")
        received++
        res.end("00000000000000000000000000000001")
      } catch (error) {
        invalid = String(error)
        res.writeHead(400).end()
      }
    })
  })
  try {
    await new Promise<void>((ok, fail) => {
      ingest.once("error", fail)
      ingest.listen(0, "127.0.0.1", ok)
    })
    const addr = ingest.address()
    if (!addr || typeof addr === "string") throw new Error("No local ingest address")
    const env = {
      ...process.env,
      HERON_TEST_INGEST_PORT: String(addr.port),
      HERON_TEST_DIAGNOSTICS_BIN: bin
    }
    // Exercise revocation first: its database is never opened with fresh consent.
    const revoked = join(root, "revoked")
    await mkdir(revoked)
    await child(
      executable,
      { ...env, HERON_TEST_CRASH_CACHE: revoked, HERON_TEST_CRASH: "1", HERON_TEST_REVOKE: "1" },
      true
    )
    await setTimeout(1000)
    if (received || invalid) throw new Error("Revoked SDK attempted an upload")
    const enabled = join(root, "enabled")
    await mkdir(enabled)
    await child(
      executable,
      { ...env, HERON_TEST_CRASH_CACHE: enabled, HERON_TEST_CRASH: "1" },
      true
    )
    // Crashpad may send on the next launch.
    await child(executable, { ...env, HERON_TEST_CRASH_CACHE: enabled }, false)
    for (let i = 0; i < 150 && !received && !invalid; i++) await setTimeout(100)
    if (invalid || received !== 1)
      throw new Error(invalid || `Expected one minidump, received ${received}`)
    console.log(
      "Revoked crash produced zero requests. Consented crash delivered one native minidump to loopback."
    )
  } finally {
    ingest.closeAllConnections()
    await new Promise<void>((ok) => ingest.close(() => ok()))
    await rm(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 250 })
  }
}
if (import.meta.main) await runTask(main)
