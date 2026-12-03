export function EditorReadError({ message, onRetry }: { message: string; onRetry: () => void }) {
  return (
    <div role="alert" style={{ margin: "auto", padding: 16, textAlign: "center" }}>
      <p>{message}</p>
      <button type="button" onClick={onRetry}>Retry</button>
    </div>
  );
}
