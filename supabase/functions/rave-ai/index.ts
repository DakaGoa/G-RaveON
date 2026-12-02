// G-RaveON's AI, behind an Edge Function so the Gemini key is never in the app's bundle:
// the site and the apps call this function, and this function calls Gemini.
//
//   chat  anyone (signed in or not): a question about the site and the events it was sent.
//   scan  the admin only: a flyer's photo -> the night's fields, or the night it already is.
//
// The scan never adds anything by itself: the app shows what was read and the admin adds it, and the
// database's own admin function still decides who may add an event.
const MODEL =
  "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent";

const CORS = {
  "access-control-allow-origin": "*",
  "access-control-allow-headers": "apikey, authorization, content-type",
  "access-control-allow-methods": "POST, OPTIONS",
};

function answer(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { ...CORS, "content-type": "application/json" },
  });
}

const ABOUT =
  `You are G-RaveON's assistant. G-RaveON is a site and app (Windows, Android) that finds
techno, house, trance and psytrance parties and festivals worldwide.

What it holds: places are filtered by date range, weekday, free entry, genre and country, and searched by
event name, artist, club or city (accents ignored). Techno, House, Trance and Psytrance are families: picking
one also matches its subgenres (Hard Techno, Melodic Techno, Afro House, Deep House, Progressive House,
Goa Trance, Forest Psy, Dark Psy and the rest). Saved filters can be kept and turned into alerts, and
artists can be followed; both raise a notification after each scan.

Tabs: Parties, Festivals, My calendar (the events someone saved, each with its own reminder), Alerts.
The list can be shown on a map (OpenStreetMap) and sorted by soonest or nearest. An event's page has its
flyer, line-up, weather, a map, sharing, and adding it to Google Calendar or an .ics file. Times are 24-hour.

Accounts are optional: signing in syncs the calendar, follows and alerts across devices, and shows "people
going" counts and a shareable public calendar. Organisers submit events from the footer; the admin reviews
them on the admin page, where the admin can also add an event straight away, edit or hide any event, fill the
start-up banner and manage paid spots (highlighted, glowing, full-page banner). "Update now" on the website
asks for a fresh scan (at most once per 30 minutes); events are otherwise scanned every 12 hours.

Event data comes from goabase.net, Festival Abroad, Urban BUG, Only Clubbing, Ticketmaster and Skiddle, plus
organisers' own submissions.

How to answer: short, plain sentences, no headings or markdown tables, at most about 120 words unless asked for
more. Use only the event list you are given for "what's on" questions; never invent an event, a venue, a date,
a price or a link. If the list does not hold the answer, say so plainly and suggest the filters or a search.
Prices are only what the list says. If asked something about G-RaveON that is not described above, say you are
not sure instead of guessing. If the person is the admin and asks to add an event from a photo, tell them to use
"Send a flyer photo" under the chat box.`;

const READ_FLYER =
  `Read this photo of a party or festival flyer and return only JSON:

{"title":"","kind":"Party","start_at":"2026-01-31T23:00","end_at":"","venue":"","city":"","country":"",
 "genres":[],"lineup":"","info":"","fee":"","url":"","duplicate_id":""}

Rules: copy only what the flyer itself says; never invent a line-up, a price, a link or a city that is not on
it. start_at is the venue's local wall time as "YYYY-MM-DDTHH:MM" (24-hour); if no time is printed, use
"23:00" for a party and "12:00" for a festival and say so in info. end_at is empty unless the flyer gives an
end time or date. kind is "Festival" for a festival, "Weekender" or multi-day camping event, else "Party".
genres must be names from the list of this site's genres you are given, best fit first, at most three; leave it
empty rather than guessing wildly. fee is the entry price exactly as printed ("10 €", "free"), or empty. url is
the flyer's or organiser's http(s) link only if it is printed on the flyer, else empty. info is at most 300
characters of what else the flyer says (artists, address, times).

duplicate_id: compare with the site's events you are given. If one of them is the very same night, put its id
there: the same date and the same title (ignoring case, punctuation and "presents"), or the same date and the
same venue and city. Different title and different venue means a new night, so leave duplicate_id empty.`;

type Row = Record<string, unknown>;

interface Ask {
  action?: string;
  message?: string;
  today?: string;
  history?: { role?: string; text?: string }[];
  events?: Row[];
  genres?: string[];
  image?: { mimeType?: string; data?: string };
}

function shave(text: unknown, max: number): string {
  const t = String(text ?? "").trim();
  return t.length > max ? t.slice(0, max) : t;
}

function eventList(rows: Row[] | undefined, max: number): string {
  return (Array.isArray(rows) ? rows : [])
    .slice(0, max)
    .map((r) =>
      JSON.stringify({
        id: shave(r.id, 80),
        title: shave(r.title, 160),
        kind: shave(r.kind, 20),
        start: shave(r.start, 20),
        end: shave(r.end, 20),
        venue: shave(r.venue, 80),
        city: shave(r.city, 60),
        country: shave(r.country, 60),
        genres: Array.isArray(r.genres) ? r.genres.slice(0, 6) : [],
        url: shave(r.url, 200),
      })
    )
    .join("\n");
}

async function gemini(
  key: string,
  body: unknown,
): Promise<{ text: string; error?: string }> {
  const reply = await fetch(`${MODEL}?key=${encodeURIComponent(key)}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!reply.ok) {
    const detail = await reply.text();
    console.error("Gemini refused:", reply.status, detail.slice(0, 400));
    if (reply.status === 429) {
      return {
        text: "",
        error: "The AI is busy right now. Try again in a minute.",
      };
    }
    return {
      text: "",
      error: "The AI couldn't answer. Try again in a moment.",
    };
  }
  const found = await reply.json();
  const parts = found?.candidates?.[0]?.content?.parts ?? [];
  const text = parts.map((p: { text?: string }) => p.text ?? "").join("")
    .trim();
  if (text) return { text };
  if (found?.promptFeedback?.blockReason) {
    return {
      text: "",
      error: "The AI couldn't answer that. Try asking in another way.",
    };
  }
  return {
    text: "",
    error: "The AI sent an empty answer. Try asking in another way.",
  };
}

/// The sign-in's own token decides who is asking, and the profiles row (read with that token) decides
/// whether they are the admin — the same check the rest of the site trusts.
async function who(
  req: Request,
): Promise<{ id: string; admin: boolean } | null> {
  const auth = req.headers.get("authorization") ?? "";
  if (!auth.toLowerCase().startsWith("bearer ")) return null;
  const site = Deno.env.get("SUPABASE_URL") ?? "";
  const key = Deno.env.get("SUPABASE_ANON_KEY") ??
    Deno.env.get("SUPABASE_PUBLISHABLE_KEY") ?? "";
  if (!site || !key) return null;
  const headers = { apikey: key, authorization: auth };
  const me = await fetch(`${site}/auth/v1/user`, { headers });
  if (!me.ok) return null;
  const user = await me.json();
  if (!user?.id) return null;
  const profile = await fetch(
    `${site}/rest/v1/profiles?id=eq.${
      encodeURIComponent(user.id)
    }&select=is_admin`,
    { headers },
  );
  const rows = profile.ok ? await profile.json() : [];
  return { id: user.id, admin: rows?.[0]?.is_admin === true };
}

function firstJson(text: string): Row | null {
  const loose = text.replace(/^```(?:json)?/i, "").replace(/```$/, "").trim();
  const start = loose.indexOf("{");
  const stop = loose.lastIndexOf("}");
  if (start < 0 || stop <= start) return null;
  try {
    const read = JSON.parse(loose.slice(start, stop + 1));
    return read && typeof read === "object" ? read : null;
  } catch {
    return null;
  }
}

Deno.serve(async (req: Request) => {
  if (req.method === "OPTIONS") return new Response("ok", { headers: CORS });
  if (req.method !== "POST") return answer({ error: "Ask with POST." }, 405);

  const key = Deno.env.get("GEMINI_API_KEY") ?? "";
  if (!key) {
    return answer(
      {
        error:
          "The AI isn't switched on yet: add GEMINI_API_KEY in Supabase (Edge Functions → Secrets).",
      },
      503,
    );
  }

  let body: Ask;
  try {
    body = await req.json();
  } catch {
    return answer({ error: "Send JSON." }, 400);
  }

  if (body.action === "scan") {
    const admin = await who(req);
    if (!admin) {
      return answer({
        error: "Sign in as the admin to add an event from a photo.",
      }, 401);
    }
    if (!admin.admin) {
      return answer({
        error: "Only the site's admin can add an event from a photo.",
      }, 403);
    }
    const data = typeof body.image?.data === "string" ? body.image.data : "";
    if (data.length < 100 || data.length > 7000000) {
      return answer({ error: "Send a flyer's photo." }, 400);
    }
    const names = (Array.isArray(body.genres) ? body.genres : []).slice(0, 120)
      .map((g) => shave(g, 60));
    const seen = eventList(body.events, 400);
    const read = await gemini(key, {
      systemInstruction: {
        parts: [{
          text: `${READ_FLYER}\n\nThis site's genres:\n${
            names.join(", ")
          }\n\nToday is ${
            shave(body.today, 10)
          }.\n\nThe site's events:\n${seen}`,
        }],
      },
      contents: [{
        role: "user",
        parts: [
          { text: "Read this flyer and return only the JSON." },
          {
            inline_data: {
              mime_type: body.image?.mimeType === "image/png"
                ? "image/png"
                : "image/jpeg",
              data,
            },
          },
        ],
      }],
      generationConfig: {
        temperature: 0.1,
        maxOutputTokens: 900,
        responseMimeType: "application/json",
        thinkingConfig: { thinkingBudget: 0 },
      },
    });
    if (read.error) return answer({ error: read.error }, 502);
    const event = firstJson(read.text);
    if (!event) {
      return answer({
        error: "The AI couldn't read this flyer. Try a clearer photo.",
      }, 502);
    }
    const duplicate = typeof event.duplicate_id === "string"
      ? event.duplicate_id
      : "";
    delete event.duplicate_id;
    return answer({ event, duplicate_id: duplicate });
  }

  // Chat: the question, the conversation so far, and the site's events it may talk about.
  const message = shave(body.message, 1500);
  if (message.length < 2) {
    return answer({ error: "Write your question first." }, 400);
  }
  const history = (Array.isArray(body.history) ? body.history : [])
    .slice(-8)
    .filter((h) => shave(h.text, 2000).length > 0)
    .map((h) => ({
      role: h.role === "model" ? "model" : "user",
      parts: [{ text: shave(h.text, 2000) }],
    }));
  const read = await gemini(key, {
    systemInstruction: {
      parts: [{
        text: `${ABOUT}\n\nToday is ${
          shave(body.today, 10)
        }.\n\nEvents on the site right now:\n${eventList(body.events, 200)}`,
      }],
    },
    contents: [...history, { role: "user", parts: [{ text: message }] }],
    generationConfig: {
      temperature: 0.4,
      maxOutputTokens: 900,
      thinkingConfig: { thinkingBudget: 0 },
    },
  });
  if (read.error) return answer({ error: read.error }, 502);
  return answer({ reply: read.text });
});
