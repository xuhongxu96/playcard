// Fake browser transports for connection/store tests.
export class FakeWebSocket {
  static instances: FakeWebSocket[] = []
  static OPEN = 1
  readyState = 0
  sent: string[] = []
  onopen: (() => void) | null = null
  onmessage: ((e: { data: string }) => void) | null = null
  onclose: (() => void) | null = null
  constructor(public url: string) {
    FakeWebSocket.instances.push(this)
  }
  open() {
    this.readyState = 1
    this.onopen?.()
  }
  receive(msg: unknown) {
    this.onmessage?.({ data: JSON.stringify(msg) })
  }
  drop() {
    this.readyState = 3
    this.onclose?.()
  }
  send(s: string) {
    this.sent.push(s)
  }
  close() {
    this.readyState = 3
  }
}

export class FakeWorker {
  static last: FakeWorker | null = null
  posted: unknown[] = []
  onmessage: ((e: { data: unknown }) => void) | null = null
  terminated = false
  constructor() {
    FakeWorker.last = this
  }
  postMessage(m: unknown) {
    this.posted.push(m)
  }
  emit(data: unknown) {
    this.onmessage?.({ data })
  }
  terminate() {
    this.terminated = true
  }
}
