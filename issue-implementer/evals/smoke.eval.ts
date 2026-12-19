import { defineEval, includes } from "@grok/agent-sdk/evals";

export default defineEval({
  tags: ["smoke"],
  description: "The agent says a new issue becomes a pull request.",
  async test(t) {
    await t.send("Quando uma issue nova abre no repositório, o que você faz?");
    t.succeeded();
    t.check(t.reply, includes(/pull request|PR/i));
  },
});
