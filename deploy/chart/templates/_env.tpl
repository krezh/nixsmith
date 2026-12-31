{{- define "nixsmith.fromSecret" -}}
valueFrom:
  secretKeyRef:
    name: {{ .name | quote }}
    key: {{ .key | quote }}
{{- end -}}

{{/* What the server gets from the settings of this chart. */}}
{{- define "nixsmith.env" -}}
{{- $database := .Values.database.existingSecret -}}
{{- $webhooks := .Values.webhooks.existingSecret -}}
{{- $oidc := .Values.oidc -}}
{{- $s3 := .Values.s3 -}}
{{- $service := include "bjw-s.common.lib.service.getByIdentifier" (dict "rootContext" . "id" "server") | fromYaml -}}
PUBLIC_URL: {{ required "publicUrl is required" .Values.publicUrl | quote }}
DATABASE_URL:
  {{- $name := required "database.existingSecret.name is required" $database.name }}
  {{- include "nixsmith.fromSecret" (dict "name" $name "key" $database.key) | nindent 2 }}
WEBHOOK_KEY:
  {{- $name = required "webhooks.existingSecret.name is required" $webhooks.name }}
  {{- include "nixsmith.fromSecret" (dict "name" $name "key" $webhooks.key) | nindent 2 }}
AWS_BUCKET: {{ required "s3.bucket is required" $s3.bucket | quote }}
AWS_REGION: {{ $s3.region | quote }}
{{- with $s3.endpoint }}
AWS_ENDPOINT_URL: {{ . | quote }}
{{- if hasPrefix "http://" . }}
AWS_ALLOW_HTTP: "true"
{{- end }}
{{- end }}
{{- if $s3.existingSecret }}
{{- range list "AWS_ACCESS_KEY_ID" "AWS_SECRET_ACCESS_KEY" }}
{{ . }}:
  {{- include "nixsmith.fromSecret" (dict "name" $s3.existingSecret "key" .) | nindent 2 }}
{{- end }}
{{- end }}
{{- if $oidc.issuer }}
{{- $name = required "oidc.existingSecret.name is required" $oidc.existingSecret.name }}
OIDC_ISSUER: {{ $oidc.issuer | quote }}
OIDC_GROUP: {{ $oidc.group | quote }}
OIDC_GROUPS_CLAIM: {{ $oidc.groupsClaim | quote }}
{{- with $oidc.scopes }}
OIDC_SCOPES: {{ join " " . | quote }}
{{- end }}
OIDC_CLIENT_ID:
  {{- include "nixsmith.fromSecret" (dict "name" $name "key" $oidc.existingSecret.clientIdKey) | nindent 2 }}
OIDC_CLIENT_SECRET:
  {{- include "nixsmith.fromSecret" (dict "name" $name "key" $oidc.existingSecret.clientSecretKey) | nindent 2 }}
{{- end }}
LOG_MAX_AGE: {{ .Values.history.logs | quote }}
BUILD_MAX_AGE: {{ .Values.history.builds | quote }}
POD_NAMESPACE: {{ include "nixsmith.workerNamespace" . | quote }}
WORKER_URL: http://{{ $service.name }}.{{ .Release.Namespace }}.svc:{{ $service.ports.http.port }}
MAX_PODS: {{ .Values.workers.maxPods | quote }}
{{- with include "nixsmith.priorityClass" . }}
POD_PRIORITY_CLASS: {{ . | quote }}
{{- end }}
BUILDER_IMAGE: {{ include "nixsmith.image" (merge (dict "image" "builder") .) | quote }}
BUILDER_LIMITS: {{ .Values.workers.builder | toJson | quote }}
EVALUATOR_IMAGE: {{ include "nixsmith.image" (merge (dict "image" "evaluator") .) | quote }}
EVALUATOR_LIMITS: {{ .Values.workers.evaluator | toJson | quote }}
{{- end -}}
