import { defineTool } from "@grok/agent-sdk/tools";
import * as z from "zod/v4";
import { ISSUE_REPO } from "../lib/repo.js";

export default defineTool({
  description: "Read one issue on mastermt/midi-maestro by number.",
  effect: "read",
  inputSchema: z.object({
    number: z.number().int().positive().describe("Issue number."),
  }),
  async execute({ number }, ctx) {
    const octokit = await ctx.host.github.getOctokit();
    const response = await octokit.rest.issues.get({
      owner: ISSUE_REPO.owner,
      repo: ISSUE_REPO.repo,
      issue_number: number,
    });
    const issue = response.data;
    return {
      number: issue.number,
      title: issue.title,
      body: issue.body ?? "",
      state: issue.state,
      url: issue.html_url,
      pullRequest: issue.pull_request !== undefined,
    };
  },
});
