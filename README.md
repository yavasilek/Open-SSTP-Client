# Open SSTP Client for Android <img src="https://github.com/kittoku/Open-SSTP-Client/raw/main/images/icon.png" height="40">

## Тестовая ветка rust-android

[Скачать APK для ARM64, 1,09 МБ](https://github.com/yavasilek/Open-SSTP-Client/raw/refs/heads/rust-android/downloads/Open-SSTP-1.10.4-rc5-arm64.apk) · [Универсальный APK, 3,45 МБ](https://github.com/yavasilek/Open-SSTP-Client/raw/refs/heads/rust-android/downloads/Open-SSTP-1.10.4-rc5.apk) · [SHA-256](downloads/SHA256SUMS-1.10.4-rc5.txt) · [Сборка из исходников](CONTRIBUTING.md#building-the-android-app)

**1.10.4-rc5** для Android 6 и новее. Установите один APK поверх RC4. Обе сборки подписаны тем же тестовым ключом, что и предыдущие версии из этой ветки. Если не знаете архитектуру телефона, выберите универсальный APK. Подпись сборок Google Play может отличаться. Сохраните резервную копию профиля перед удалением приложения. Экспортированный JSON содержит пароль в открытом виде.

### Интерфейс на Rust

<img alt="Главная" src="images/rust-home.png" width="29%"> <img alt="Настройки" src="images/rust-settings.png" width="29%"> <img alt="Профили" src="images/rust-profiles.png" width="29%">

- На вкладке **Главная** введите сервер, логин и пароль или нажмите **Импорт профиля**. Для подключения нажмите верхнюю карточку с переключателем и разрешите Android создать VPN. При ошибке под переключателем появится сообщение. Для доступа из шторки нажмите **Добавить плитку VPN**. На Android 7–12 добавьте плитку вручную в редакторе быстрых настроек.
- Чтобы направить весь IPv4-трафик через Keenetic, откройте **Настройки**, включите **Весь трафик через VPN** и выключите **Правила для приложений**. Это значения по умолчанию для нового профиля. Импорт сохраняет параметры из файла. Политику выхода в интернет для VPN-клиента назначьте на роутере. Настройки соединения применяются при следующем подключении.
- На вкладке **Профили** сохраните текущие настройки под именем или загрузите сохранённые. Есть импорт и экспорт JSON, подтверждение замены и удаления. Сброс текущих настроек сохраняет именованные профили.

Язык интерфейса зависит от языка Android. Доступны русский и английский, светлая и тёмная темы. Часть технических сообщений остаётся на английском.

### TLS для Keenetic

В разделе **Настройки → Расширенные настройки → TLS** оставьте **Версия TLS → DEFAULT**. Включите **Проверять имя сервера** и выключите **Только выбранные шифры**. В поле **Сервер** укажите доменное имя из сертификата. IP-адрес подходит, только если он указан в сертификате как IP-адрес.

- Поддерживаются TLS 1.2 и 1.3. При явном выборе TLS 1.0, 1.1 или несовместимых шифров в старом профиле верните значения выше.
- По умолчанию используются системные и пользовательские доверенные сертификаты Android. **Свои доверенные сертификаты** заменяют этот набор сертификатами из указанной папки. Для частного центра сертификации выберите проверенный сертификат этого центра. Сервер должен отдавать промежуточные сертификаты вместе с сертификатом сервера.
- При пользовательском SNI имя в сертификате по-прежнему сверяется с именем VPN-сервера. Версия TLS и согласованный набор шифров отображаются на главном экране после подключения.

### Граница между Rust и Android

[Интерфейс на Rust](native/sstp-wire/src/ui) задаёт экраны, поля, зависимости настроек, навигацию, поиск приложений, обработку действий и диалоги. Rust создаёт стандартные виджеты Android через JNI. Android рисует их, обрабатывает касания и показывает системную клавиатуру.

[Ядро на Rust](native/sstp-wire/src) открывает TCP-соединение, обрабатывает HTTP CONNECT, выполняет рукопожатие TLS с rustls, проверяет цепочку сертификатов и имя сервера, шифрует и расшифровывает трафик. Сертификат текущего TLS-сеанса используется для привязки SSTP. Один цикл обрабатывает TCP и TUN без передачи пакетов через Kotlin.

В Rust также работают SSTP, LCP, PAP, MS-CHAPv2, EAP-MSCHAPv2, IPCP, IPv6CP, маршруты, переподключение и обработка профилей. Нативная библиотека обязательна.

Kotlin связывает Rust с жизненным циклом Activity и VpnService, передаёт события Android, получает разрешения, обращается к хранилищу настроек, файлам, сертификатам и списку приложений. Он также вызывает VpnService.protect(), создаёт интерфейс VPN, обслуживает уведомления и плитку.

## Upstream documentation

This is an open-sourced Secure Socket Tunneling Protocol (MS-SSTP) client for Android, developed for accessing to 
[VPN Azure Cloud](https://www.vpnazure.net/) (or [SoftEther VPN Server](https://www.softether.org/)). 
So no test with other servers is done. Its behavior may be still unstable.

## Installation
You can download and install the latest version via [Google Play](https://play.google.com/store/apps/details?id=kittoku.osc).
Some of previous versions are released as apk file on [the releases page](https://github.com/kittoku/Open-SSTP-Client/releases).

## Usage
Enter `Host`, `Username` and `Password` preferences and turn the switch on. If a key icon gets to show on 
the right side of the status bar, establishing a VPN connection has been succeeded. To disconnect 
the connection, turn the switch off in the home tab or tap the notification. You can save/load the 
profile from the upper-right option menu.  
<br>
<img src="images/example_home.png" width=20%>
<img src="images/example_setting_1.png" width=20%>
<img src="images/example_setting_2.png" width=20%>
<img src="images/example_tile.png" width=20%>


## Setting tab
Some settings to be noted are written below:

### Specify Trusted Certificates (TLS)
When enabled, the selected directory supplies the entire trust store for this connection.
Verify the origin of certificates before adding them. The server should supply the leaf and
intermediate certificates. Keep hostname verification enabled.

### PPP Network Protocol
You can choose what network protocol PPP layer tries enabling. Remember, IPv6 option just gives the device 
a link local address, never guarantees that you can communicate perfectly with IPv6 protocol.

### Custom DNS Server Address
You can specify DNS server to use in this option. Packets associated with this address is routed to 
the VPN tunnel. If you specify a IPv4(v6) address and disable IPv4(v6) network,
domain names possibly cannot be resolved.

### Enable App-Based Rule
With `Select Allowed/Disallowed Apps` option, you can specify the apps which can/cannot use the VPN tunnel.
Even allowed apps cannot use the VPN tunnel if their routes are not on the routing table.
So when you use this option, enabling `Add Default Route` option is recommended.


## Notice
* `Host` preference can also contain IP address, but cannot include a port number. You can configure it in
the setting tab.

* This branch supports PAP, MS-CHAPv2 and EAP-MSCHAPv2.
* Only TLS 1.2 and TLS 1.3 suites supported by rustls are offered. Older profile
  settings that explicitly select unsupported versions or suites require an update.

## Debugging
Check **Current Status** for connection errors or negotiated TLS parameters.
Remove credentials and identifying details before sharing any diagnostic information.

## License
Licensed under MIT. Be sure you use this software at your own risk.
