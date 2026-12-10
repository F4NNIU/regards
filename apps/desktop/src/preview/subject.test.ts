import { describe, expect, it } from "vitest";
import { forwardSubject, replySubject } from "./subject";

// The same table as `subjects_do_not_pile_up_prefixes` in `regards-core`, so
// the preview and the daemon cannot drift apart.
const cases: [subject: string, replied: string, forwarded: string][] = [
  ["Plans", "Re: Plans", "Fwd: Plans"],
  ["回复：季度预算", "Re: 季度预算", "Fwd: 季度预算"],
  ["Re: 回复：季度预算", "Re: 季度预算", "Fwd: 季度预算"],
  ["Fw:回复：会议纪要", "Re: Fwd: 会议纪要", "Fwd: 会议纪要"],
  ["RE :  转发：Re:Fwd: 周报", "Re: Fwd: 周报", "Fwd: 周报"],
  ["RE[2]: Plans", "Re: Plans", "Fwd: Plans"],
  ["Fwd: Re: Plans", "Re: Fwd: Plans", "Fwd: Plans"],
  ["Re: Plans", "Re: Plans", "Fwd: Plans"],
  ["AW: Pläne", "Re: Pläne", "Fwd: Pläne"],
  ["TR: Plans", "Re: Fwd: Plans", "Fwd: Plans"],
  // A word that is no prefix stays where it is.
  ["Réunion: notes", "Re: Réunion: notes", "Fwd: Réunion: notes"],
  ["Refund: notes", "Re: Refund: notes", "Fwd: Refund: notes"],
  ["", "Re: ", "Fwd: "],
  ["Re: ", "Re: ", "Fwd: "],
  ["   ", "Re: ", "Fwd: "],
];

describe("a reply's and a forward's subject", () => {
  it("keep one prefix each, in English", () => {
    for (const [subject, replied, forwarded] of cases) {
      expect(replySubject(subject), `${subject} replied to`).toBe(replied);
      expect(forwardSubject(subject), `${subject} forwarded`).toBe(forwarded);
    }
  });

  it("do not change when cleaned again", () => {
    for (const [, replied, forwarded] of cases) {
      expect(replySubject(replied), `${replied} replied to again`).toBe(replied);
      expect(forwardSubject(forwarded), `${forwarded} forwarded again`).toBe(forwarded);
    }
  });
});
