// Each PC's live line: one Durable Object per PC holds its WebSocket. It hibernates between
// messages, so a quiet PC costs nothing. Used for online status, settings that apply straight
// away, "Sam is connecting to help you", and telling a removed PC it was disconnected (code 4001).
import { DurableObject } from "cloudflare:workers";
import { now, type Env } from "./util";

const OPEN = 1;

export class DeviceLink extends DurableObject<Env> {
	/** The Worker forwards the PC's WebSocket upgrade here, after checking its token. */
	async fetch(request: Request): Promise<Response> {
		const deviceId = Number(request.headers.get("x-alo-device"));
		const hello = decodeURIComponent(request.headers.get("x-alo-hello") ?? "");
		for (const old of this.ctx.getWebSockets()) {
			try {
				old.close(1000, "replaced by a newer connection");
			} catch {
				// already closed
			}
		}
		const pair = new WebSocketPair();
		const [client, server] = [pair[0], pair[1]];
		this.ctx.acceptWebSocket(server);
		server.serializeAttachment({ deviceId });
		if (hello) server.send(hello);
		return new Response(null, { status: 101, webSocket: client });
	}

	/** The PC sends a small "ping" every 30 s. */
	async webSocketMessage(ws: WebSocket): Promise<void> {
		await this.seen(ws);
	}

	async webSocketClose(ws: WebSocket, code: number, reason: string): Promise<void> {
		try {
			ws.close(code === 1005 || code === 1006 ? 1000 : code, reason);
		} catch {
			// already closed
		}
		await this.seen(ws);
	}

	private async seen(ws: WebSocket): Promise<void> {
		const { deviceId } = (ws.deserializeAttachment() ?? {}) as { deviceId?: number };
		if (deviceId) await this.env.DB.prepare("UPDATE devices SET last_seen=? WHERE id=?").bind(now(), deviceId).run();
	}

	private open(): WebSocket[] {
		return this.ctx.getWebSockets().filter((ws) => ws.readyState === OPEN);
	}

	async online(): Promise<boolean> {
		return this.open().length > 0;
	}

	/** Sends a message to the PC; false if it isn't connected. */
	async send(text: string): Promise<boolean> {
		let sent = false;
		for (const ws of this.open()) {
			try {
				ws.send(text);
				sent = true;
			} catch {
				// dropped: the PC reconnects by itself
			}
		}
		return sent;
	}

	/** The family removed this PC: close with 4001 so the app knows not to reconnect. */
	async revoke(): Promise<void> {
		for (const ws of this.ctx.getWebSockets()) {
			try {
				ws.close(4001, "this PC was removed from the family");
			} catch {
				// already closed
			}
		}
	}
}
