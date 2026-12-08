# Multi-stage build for the React/Vite SPA.
FROM oven/bun:1.3.14-alpine AS builder

WORKDIR /app

COPY package.json bun.lock ./
RUN --mount=type=cache,target=/root/.bun/install/cache \
    bun install --frozen-lockfile

COPY . .

# Empty by default: Caddy on the host serves both the API and the SPA from the
# same origin (ekowayhardware.com), so relative "/api/..." fetches resolve
# without a build-time override.
ARG VITE_API_URL=
ENV VITE_API_URL=$VITE_API_URL
ARG VITE_ENABLE_SHOP=false
ENV VITE_ENABLE_SHOP=$VITE_ENABLE_SHOP
ARG VITE_ENABLE_ADMIN=false
ENV VITE_ENABLE_ADMIN=$VITE_ENABLE_ADMIN
ARG VITE_ENABLE_DELIVERY=false
ENV VITE_ENABLE_DELIVERY=$VITE_ENABLE_DELIVERY
ARG VITE_ENABLE_PURCHASE=false
ENV VITE_ENABLE_PURCHASE=$VITE_ENABLE_PURCHASE
ARG VITE_SHOW_PUBLIC_PRICES=false
ENV VITE_SHOW_PUBLIC_PRICES=$VITE_SHOW_PUBLIC_PRICES
ARG VITE_SHOW_PRODUCT_IMAGES=false
ENV VITE_SHOW_PRODUCT_IMAGES=$VITE_SHOW_PRODUCT_IMAGES
ARG VITE_HIDE_PREVIEW_NOTICE=false
ENV VITE_HIDE_PREVIEW_NOTICE=$VITE_HIDE_PREVIEW_NOTICE
ARG VITE_ENABLE_CARD_PAY=false
ENV VITE_ENABLE_CARD_PAY=$VITE_ENABLE_CARD_PAY
# Public Cloudflare Turnstile site key — safe to bake into the bundle; the paired secret
# stays server-side. Empty = widgets render nothing and the backend's fail-open applies.
ARG VITE_TURNSTILE_SITE_KEY=
ENV VITE_TURNSTILE_SITE_KEY=$VITE_TURNSTILE_SITE_KEY

RUN bun run build && \
    if [ "$VITE_SHOW_PRODUCT_IMAGES" != "true" ]; then rm -rf /app/dist/product-images; fi

FROM nginx:1.31-alpine

COPY nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=builder /app/dist /usr/share/nginx/html

RUN addgroup -g 1000 appuser && \
    adduser -D -u 1000 -G appuser appuser && \
    chmod -R a+rX /usr/share/nginx/html && \
    chown -R appuser:appuser /var/cache/nginx /var/log/nginx && \
    touch /var/run/nginx.pid && \
    chown appuser:appuser /var/run/nginx.pid

EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=10s --start-period=30s --retries=3 \
    CMD wget -qO- http://localhost:8080/health >/dev/null || exit 1

USER appuser

CMD ["nginx", "-g", "daemon off;"]
