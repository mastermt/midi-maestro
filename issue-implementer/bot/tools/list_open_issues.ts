import { defineTool } from "@grok/agent-sdk/tools";
import * as z from "zod/v4";
import { ISSUE_REPO } from "../lib/repo.js";

export default defineTool({
  description: "List open issues on mastermt/midi-maestro. Pull requests are omitted.",
  effect: "read",
  inputSchema: z.object({}),
  async execute(_input, ctx) {
    const octokit = await ctx.host.github.getOctokit();
    const response = await octokit.rest.issues.listForRepo({
      owner: ISSUE_REPO.owner,
      repo: ISSUE_REPO.repo,
      state: "open",
      per_page: 50,
    });
    const issues = response.data
      .filter((issue) => issue.pull_request === undefined)
      .map((issue) => ({
        number: issue.number,
        title: issue.title,
        url: issue.html_url,
      }));
    return { repository: ISSUE_REPO.fullName, issues };
  },
});
