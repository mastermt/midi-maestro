// Each person gets their own memory. To turn memory off, delete this file,
// tools/recall_memory.ts, and the "## Memory" section of instructions.md.
import { memoryHook, perUser } from "@grok/agent-sdk/memory";

export default memoryHook({ scope: perUser });
