import { useAnswerBinding } from "./decision-card"

/** #EXP-2382 tests: THE composer's answer mode, reduced to its field, a
 *  file input and its send (the app's SessionComposer drives the same binding). */
export function TestAnswerComposer() {
  const answering = useAnswerBinding()
  if (!answering) return null
  return (
    <div data-testid="test-answer-composer">
      <span>{answering.label}</span>
      <textarea aria-label="answer" value={answering.text} onChange={(event) => answering.setText(event.target.value)} />
      <input
        aria-label="answer files"
        type="file"
        onChange={(event) => answering.attach?.(Array.from(event.target.files ?? []), answering.text.length)}
      />
      {answering.strip}
      <button type="button" disabled={answering.sendDisabled} onClick={() => answering.send()}>
        answer send
      </button>
    </div>
  )
}
