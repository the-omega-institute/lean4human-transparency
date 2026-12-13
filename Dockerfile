FROM node:24-alpine AS ui
WORKDIR /app/web
COPY web/package*.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

FROM node:24-alpine
WORKDIR /app
COPY api/ api/
COPY plugins/ plugins/
COPY --from=ui /app/web/dist/ web/dist/
ENV LOG_DIR=/data PORT=8080
USER 65532:65532
EXPOSE 8080
CMD ["node","api/main.ts"]
