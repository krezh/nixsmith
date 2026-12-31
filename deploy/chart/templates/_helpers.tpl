{{- define "nixsmith.name" -}}
{{- include "bjw-s.common.lib.chart.names.fullname" . | trunc 50 | trimSuffix "-" -}}
{{- end -}}

{{- define "nixsmith.labels" -}}
{{- include "bjw-s.common.lib.metadata.allLabels" . | trim -}}
{{- end -}}

{{/* Labels that only the server's pods have. */}}
{{- define "nixsmith.selector" -}}
{{- $controller := dict "identifier" "server" -}}
{{- include "bjw-s.common.lib.controller.metadata.selectorLabels" (dict "rootContext" . "controllerObject" $controller) -}}
{{- end -}}

{{- define "nixsmith.serviceAccount" -}}
{{- $account := include "bjw-s.common.lib.serviceAccount.getByIdentifier" (dict "rootContext" . "id" "server") | fromYaml -}}
{{- required "serviceAccount.server is required" $account.name -}}
{{- end -}}

{{- define "nixsmith.image" -}}
{{- $image := index .Values.images .image -}}
{{ $image.repository }}:{{ $image.tag | default .Chart.AppVersion }}
{{- end -}}

{{- define "nixsmith.workerNamespace" -}}
{{- .Values.workers.namespace | default (printf "%s-builds" .Release.Namespace) -}}
{{- end -}}

{{- define "nixsmith.priorityClass" -}}
{{- $class := .Values.workers.priorityClass -}}
{{- if $class.name -}}
{{- $class.name -}}
{{- else if $class.create -}}
{{- printf "%s-builds" (include "nixsmith.name" .) -}}
{{- end -}}
{{- end -}}

{{- define "nixsmith.host" -}}
{{- (urlParse .Values.publicUrl).host | splitList ":" | first -}}
{{- end -}}
