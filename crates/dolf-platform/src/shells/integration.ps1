$Global:DolfTermPrompt = $function:prompt
function Global:prompt {
    $__dolfOk = $global:?
    $__dolfSays = '{0}]133;D{0}\{0}]9;9;{1}{0}\' -f [char]27, $ExecutionContext.SessionState.Path.CurrentFileSystemLocation.ProviderPath
    if ($ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage') { $Host.UI.Write($__dolfSays) } else { Write-Host -NoNewline $__dolfSays }
    if (-not $__dolfOk) { Write-Error 'failed' -ErrorAction Ignore }
    & $Global:DolfTermPrompt
}
