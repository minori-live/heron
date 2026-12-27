import { join } from "node:path"
import { cargoHostArguments } from "./cargo-host.ts"
import { rustTarget } from "./rust-target.ts"
import {
  captureCommand,
  cargoExecutable,
  runCommand,
  runTask,
  WORKSPACE_ROOT
} from "./task-process.ts"

const build = "target/vst3-fixtures"
const fixtures = [
  { name: "again", folder: "again", kind: "effect", id: "41347FD6FED64094AFBB12B7DBA1D441" },
  {
    name: "note-expression-synth",
    folder: "note_expression_synth",
    kind: "instrument",
    id: "41466D9BB0654576B641098F686371B3"
  }
]

interface ProbeResult {
  supported: boolean
  buses: { direction: string; kind: string; channels: number }[]
}

await runTask(async () => {
  const target = await rustTarget()
  await runCommand("cmake", [
    "-S",
    ".",
    "-B",
    build,
    "-DHERON_BUILD_VST3_FIXTURES=ON",
    "-DCMAKE_BUILD_TYPE=Debug"
  ])
  for (const { name, folder, kind, id } of fixtures) {
    const sample = join(build, "third_party/vst3sdk/public.sdk/samples/vst", folder)
    await runCommand("cmake", ["--build", sample, "--config", "Debug", "--target", name])

    // Run the layout probe directly so a crash during plug-in teardown fails the task.
    const bundle = join(WORKSPACE_ROOT, build, "VST3/Debug", name + ".vst3")
    const args = [
      "run",
      "--locked",
      "-p",
      "heron-vst3-host",
      "--bin",
      "heron-vst3-probe",
      "--",
      bundle
    ]
    const output = await captureCommand(cargoExecutable(), cargoHostArguments(args, target), {
      env: { ...process.env, HERON_VST3_PROBE_CLASS: id, HERON_VST3_PROBE_LAYOUT: kind + ":stereo" }
    })
    const result = JSON.parse(output.trim().split("\n").at(-1) ?? "") as ProbeResult
    const stereo = result.buses.some(
      (bus) => bus.direction === "output" && bus.kind === "main" && bus.channels === 2
    )
    if (!result.supported || !stereo) throw new Error(name + " failed stereo processing")
  }
})
