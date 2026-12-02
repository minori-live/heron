import { createHash } from "node:crypto"
import {
  chmod,
  cp,
  mkdir,
  mkdtemp,
  readFile,
  readdir,
  rename,
  rm,
  writeFile
} from "node:fs/promises"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { parseArgs } from "node:util"
import { captureCommand, runCommand, runTask, WORKSPACE_ROOT } from "./task-process.ts"

const version = "1-alpha-20251107-1"
const tools = {
  x64: ["x86_64", "c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d"],
  arm64: ["aarch64", "620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff"]
} as const

async function linuxdeploy(directory: string, architecture: string, digest: string) {
  const name = `linuxdeploy-${architecture}.AppImage`
  const path = join(directory, name)
  let bytes: Buffer
  try {
    bytes = await readFile(path)
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error
    const url = `https://github.com/linuxdeploy/linuxdeploy/releases/download/${version}/${name}`
    const response = await fetch(url)
    if (!response.ok)
      throw new Error(`Downloading ${name} failed (${response.status})`, { cause: error })
    bytes = Buffer.from(await response.arrayBuffer())
  }
  if (createHash("sha256").update(bytes).digest("hex") !== digest) {
    throw new Error(`Checksum mismatch for ${path}`)
  }
  const candidate = join(directory, `${name}.${process.pid}`)
  await writeFile(candidate, bytes, { mode: 0o755 })
  await rename(candidate, path)
  await chmod(path, 0o755)
  return path
}

await runTask(async () => {
  if (process.platform !== "linux" || (process.arch !== "arm64" && process.arch !== "x64")) {
    throw new Error("Build the AppImage on Linux x64 or ARM64")
  }
  const { values } = parseArgs({
    options: { build: { type: "string", default: "target/native-package" } }
  })
  const [architecture, digest] = tools[process.arch]
  const cache = join(WORKSPACE_ROOT, "target", "appimage-tools", version)
  await mkdir(cache, { recursive: true })
  const tool = await linuxdeploy(cache, architecture, digest)
  const stage = await mkdtemp(join(tmpdir(), "heron-appimage-"))
  try {
    const app = join(stage, "AppDir")
    const usr = join(app, "usr")
    await runCommand("cmake", ["--install", resolve(values.build), "--prefix", usr])
    // GTK looks up its schemas at runtime. gtk4-deps are discovered from the
    // host executable by linuxdeploy, while the XML files have no ELF edges.
    const data = (await captureCommand("pkg-config", ["--variable=prefix", "gtk4"])).trim()
    const system = join(data, "share", "glib-2.0", "schemas")
    const schemas = join(usr, "share", "glib-2.0", "schemas")
    await mkdir(schemas, { recursive: true })
    for (const file of await readdir(system)) {
      if (file.startsWith("org.gtk.") && file.endsWith(".xml"))
        await cp(join(system, file), join(schemas, file))
    }
    await runCommand("glib-compile-schemas", [schemas])
    const productVersion = (await readFile(join(WORKSPACE_ROOT, "VERSION"), "utf8")).trim()
    const output = join(
      WORKSPACE_ROOT,
      "release",
      "native",
      `Heron-Native-${productVersion}-${architecture}.AppImage`
    )
    await mkdir(join(WORKSPACE_ROOT, "release", "native"), { recursive: true })
    await runCommand(
      tool,
      [
        "--appdir",
        app,
        "--desktop-file",
        join(usr, "share/applications/heron-native.desktop"),
        "--icon-file",
        join(usr, "share/icons/hicolor/256x256/apps/heron-native.png"),
        "--executable",
        join(usr, "bin/heron-native-desktop"),
        "--output",
        "appimage"
      ],
      {
        cwd: stage,
        env: { ...process.env, APPIMAGE_EXTRACT_AND_RUN: "1", NO_STRIP: "1", OUTPUT: output }
      }
    )
  } finally {
    await rm(stage, { recursive: true, force: true })
  }
})
