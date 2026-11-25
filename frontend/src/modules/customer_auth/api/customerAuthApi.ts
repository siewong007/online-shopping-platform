import { requestJson, setCustomerAuthToken, turnstileHeaders } from "../../../shared/api/http";
import type {
  CustomerAuthPayload,
  CustomerLoginInput,
  CustomerMePayload,
  CustomerRegisterInput,
  CustomerSession
} from "../types";

export async function register(
  input: CustomerRegisterInput,
  turnstileToken?: string | null
): Promise<CustomerAuthPayload> {
  const payload = await requestJson<CustomerAuthPayload>(
    "/api/account/register",
    {
      method: "POST",
      headers: { "Content-Type": "application/json", ...turnstileHeaders(turnstileToken) },
      body: JSON.stringify(input)
    },
    "public"
  );

  setCustomerAuthToken(payload.token);
  return payload;
}

export async function login(
  input: CustomerLoginInput,
  turnstileToken?: string | null
): Promise<CustomerAuthPayload> {
  const payload = await requestJson<CustomerAuthPayload>(
    "/api/account/login",
    {
      method: "POST",
      headers: { "Content-Type": "application/json", ...turnstileHeaders(turnstileToken) },
      body: JSON.stringify(input)
    },
    "public"
  );

  setCustomerAuthToken(payload.token);
  return payload;
}

export async function logout(): Promise<void> {
  try {
    await requestJson<void>("/api/account/logout", { method: "POST" }, "customer");
  } finally {
    setCustomerAuthToken(null);
  }
}

export function fetchMe(): Promise<CustomerMePayload> {
  return requestJson<CustomerMePayload>("/api/account/me", {}, "customer");
}

export function fetchSessions(): Promise<CustomerSession[]> {
  return requestJson<CustomerSession[]>("/api/account/sessions", {}, "customer");
}

export function logoutSession(sessionId: number): Promise<void> {
  return requestJson<void>(`/api/account/sessions/${sessionId}`, { method: "DELETE" }, "customer");
}

export function logoutOtherSessions(): Promise<void> {
  return requestJson<void>("/api/account/sessions/others", { method: "DELETE" }, "customer");
}

export function requestPasswordReset(
  email: string,
  turnstileToken?: string | null
): Promise<{ accepted: boolean }> {
  return requestJson<{ accepted: boolean }>(
    "/api/account/password-reset/request",
    {
      method: "POST",
      headers: { "Content-Type": "application/json", ...turnstileHeaders(turnstileToken) },
      body: JSON.stringify({ email })
    },
    "public"
  );
}

export async function confirmPasswordReset(input: {
  token: string;
  new_password: string;
}): Promise<CustomerAuthPayload> {
  const payload = await requestJson<CustomerAuthPayload>(
    "/api/account/password-reset/confirm",
    {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(input)
    },
    "public"
  );

  setCustomerAuthToken(payload.token);
  return payload;
}
