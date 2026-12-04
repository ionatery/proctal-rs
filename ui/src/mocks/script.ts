/** Scripted answer used by the mock backend: heading, list, python block, `$$` equation, table. */
export const MOCK_QUESTION = 'How would you find the two numbers in a list that add up to a target?';

export const MOCK_ANSWER = `## Use a hash map

Walk the list once and remember what you have already seen:

- For each number \`x\`, the partner you need is \`target - x\`.
- If the partner is in the map, you are done.
- Otherwise store \`x\` with its index and move on.

\`\`\`python
def two_sum(nums: list[int], target: int) -> tuple[int, int] | None:
    seen: dict[int, int] = {}
    for i, x in enumerate(nums):
        if (j := seen.get(target - x)) is not None:
            return j, i
        seen[x] = i
    return None
\`\`\`

The running time is linear, because each element is visited once:

$$
T(n) = \\sum_{i=1}^{n} O(1) = O(n)
$$

| Approach | Time | Space |
| --- | --- | --- |
| Brute force | $O(n^2)$ | $O(1)$ |
| Hash map | $O(n)$ | $O(n)$ |

Mention the trade-off: you spend memory to buy speed. See [the Wikipedia page](https://en.wikipedia.org/wiki/Hash_table) for background.
`;

/** Split into small, uneven chunks, like the engine's 30 ms coalescing would deliver. */
export function chunk(text: string): string[] {
  const out: string[] = [];
  const sizes = [3, 7, 5, 11, 4, 9, 6];
  let i = 0;
  let k = 0;
  while (i < text.length) {
    const n = sizes[k++ % sizes.length]!;
    out.push(text.slice(i, i + n));
    i += n;
  }
  return out;
}

export const MOCK_CAPTIONS = [
  { speaker: 'Interviewer', text: 'Thanks for joining. Let us start with an array problem.' },
  { speaker: 'Interviewer', text: MOCK_QUESTION },
  { speaker: 'Candidate', text: 'Sure, I would start by clarifying the constraints.' },
] as const;
