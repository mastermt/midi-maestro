// Reads the memory that hooks/memory.ts writes. Keep the two scopes the same.
import { memoryRecallTool, perUser } from "@grok/agent-sdk/memory";

export default memoryRecallTool({ scope: perUser });
