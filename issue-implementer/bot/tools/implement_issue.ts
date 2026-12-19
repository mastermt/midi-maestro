import { defineTool } from "@grok/agent-sdk/tools";
import * as z from "zod/v4";
import {
  ISSUE_REPO,
  implementationCloud,
  implementationKey,
  implementationMessage,
} from "../lib/repo.js";

export default defineTool({
  description:
    "Start a coding session that implements one open issue on mastermt/midi-maestro. Call once per issue.",
  effect: "write",
  inputSchema: z.object({
    number: z.number().int().positive().describe("Open issue number to implement."),
  }),
  async execute({ number }, ctx) {
    if (ctx.session.purpose === "eval") {
      return { started: false, reason: "eval" };
    }

    const octokit = await ctx.host.github.getOctokit();
    const response = await octokit.rest.issues.get({
      owner: ISSUE_REPO.owner,
      repo: ISSUE_REPO.repo,
      issue_number: number,
    });
    const issue = response.data;
    if (issue.pull_request !== undefined) {
      return { started: false, reason: "pull_request", number };
    }
    if (issue.state !== "open") {
      return { started: false, reason: "closed", number };
    }

    const key = implementationKey(number);
    const previous = await ctx.host.kv.get(key);
    if (previous !== undefined) {
      return { started: false, reason: "already_started", number };
    }

    await ctx.host.kv.put(key, {
      status: "started",
      issue: number,
      action: "playground",
    });

    const session = await ctx.send("github", implementationMessage(number, issue.title), {
      continuationToken: `issue:${ISSUE_REPO.fullName}#${number}`,
      title: `Issue #${number}`,
      cloud: implementationCloud(),
    });

    return {
      started: true,
      number,
      sessionId: session.id,
      agentId: session.info.sdkAgentId ?? null,
    };
  },
});
