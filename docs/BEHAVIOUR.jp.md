# 利用者の行動と期待する結果（BDD 表）

この表は、Menreiki の利用者がとりうる行動を、結果を変える状態ごとに Given / When / Then で書いたものである。Then は利用者が期待する結果であり、いまの実装の説明ではない。

列の意味：

- 固定する試験：その Then を確かめている試験。`パス::試験名` で書く。無ければ「なし」。
- いまの動き：一致（コードを読んで Then どおり）／相違（コードを読んで Then と食い違う。根拠の file:line を書く）／未確認（読み切っていない、または実行しないと分からない）。

更新のしかた：

1. 行動か状態を足したら、その行を足す。Then は利用者の期待で書き、実装に合わせて書き換えない。
2. 試験を足したら「固定する試験」を埋める。
3. 相違を直したら「相違」を「一致」に替え、固定する試験を書く。相違は、まず失敗する試験を書いてから直す。

状態の呼び名：初回（設定ファイル無し）、既存プロジェクト、壊れたプロジェクト（JSON 破損、`pages/`・`findings/` 欠落）、旧版／新版プロジェクト（`schema_version` 違い、旧名 `project.json`）、書込不可（読み取り専用フォルダー、権限無し）、移動したプロジェクト（取り込み元ファイルが元の場所に無い）、OCR 言語パック無し、LLM 無し（ローカル端点が無い）／遠隔端点、サンプル。

試験の置き場所の略記：`cli/` = `apps/cli/tests/`、`project/` = `crates/menreiki-project/tests/`、`e2e/` = `apps/desktop/e2e/`。

---

## 1. 取り込み（CLI `import`、デスクトップ「取り込む」）

| # | Given | When | Then | 固定する試験 | いまの動き |
|---|---|---|---|---|---|
| I1 | 読める PDF があり、`<名前>.menreiki` は無い | `menreiki import a.pdf` | `a.menreiki/` ができ、`source/a.pdf` と `project.mnrk` が書かれ、作成先が表示される | cli/import.rs::import_command_defaults_project_dir_beside_input、project/import.rs::import_copies_source_and_writes_manifest | 一致 |
| I2 | 同上 | `import a.pdf --project X` | X に作られる | cli/import.rs::import_command_creates_project_directory | 一致 |
| I3 | 入力パスが存在しない | import | 失敗し、入力が読めないと表示される。フォルダーは作られない | cli/import.rs::import_command_fails_on_missing_input、project/import.rs::import_reports_missing_input | 一致 |
| I4 | 既存プロジェクトがある | 同じ文書をもう一度 import（取り込みの繰り返し） | 既存を上書きせず失敗し、既存フォルダーを示す | project/import.rs::import_refuses_existing_project_dir、::inspect_and_refused_import_leave_the_existing_project_untouched | 一致 |
| I5 | 既存プロジェクトが同じバイト列から作られている | デスクトップで同じ文書を取り込む | 「既存のプロジェクトを開く」が出る | src-tauri/src/lib.rs::tests::existing_project_folder_serializes_with_its_comparison（直列化のみ）、project/import.rs::inspect_recognizes_the_same_source | 一致（画面のボタン表示は e2e なし） |
| I6 | 同名で中身の違う文書の既存プロジェクトがある | デスクトップで取り込む | 既存を開く案内は出ない（別文書の結果を見せない） | project/import.rs::inspect_rejects_a_replaced_revision_under_the_same_name | 一致 |
| I7 | 入力が PDF・PNG・JPEG でない（テキストなど） | CLI `import note.txt` | 取り込み時に形式が違うと断られる | なし | 相違：形式を見ずにコピーして成功する（crates/menreiki-project/src/import.rs:26-47）。失敗は次の analyze で pdfium の誤りとして出る |
| I8 | 暗号化 PDF・壊れた PDF | import → analyze | どちらかの段で「開けない PDF」と分かる言葉で止まる | なし | 未確認（import は通る。analyze の文言は pdfium 依存） |
| I9 | 出力先の親フォルダーが書込不可 | import | 失敗し、書けないと表示される。半端なフォルダーは残らない | なし | 未確認（失敗は ImportError::Project。途中で失敗したときの片付けは無い：import.rs:39-45） |
| I10 | — | import の途中で CLI を強制終了 | 次の import が通るか、半端なプロジェクトと分かる | なし | 未確認（`source/` だけで `project.mnrk` が無いフォルダーが残り得る。次の import は「既に存在」で断られる） |
| I11 | デスクトップ、ホーム画面 | 「取り込む」でダイアログを開き取消す | 何も起きない | なし | 一致（HomeView.tsx:126） |
| I12 | デスクトップ | ファイルをウィンドウにドラッグ＆ドロップ | 取り込まれる、または対応していないと分かる | なし | 未確認（ドロップを受ける処理が src に無い） |

## 2. プロジェクトを開く（「プロジェクトを開く」、`.mnrk` 関連付け、起動引数、サンプル）

| # | Given | When | Then | 固定する試験 | いまの動き |
|---|---|---|---|---|---|
| O1 | 既存プロジェクト | フォルダーまたは `project.mnrk` を指定して開く | どちらでも同じプロジェクトが開く | project/open_compat.rs::resolve_accepts_the_directory_or_the_manifest_file | 一致 |
| O2 | 旧版プロジェクト（`project.json`） | 開く | 開ける。設定を保存すると `project.mnrk` になる | project/open_compat.rs::legacy_project_json_still_loads（開けることだけ。保存後に `project.mnrk` になることは固定なし） | 一致 |
| O3 | 新版プロジェクト（`schema_version` がこの版より大きい） | 開く、または検出器・無視リストを保存 | 新しすぎると知らされる。知らない項目は保存で消えない | なし | 相違：`schema_version` はどこでも比べられない（crates/menreiki-project/src/manifest.rs:132-141）。知らない項目は読み捨てられ、`save_project_settings` が書き戻すと消える（manifest.rs:120-128） |
| O4 | `project.mnrk` が壊れた JSON | 開く | 壊れていると表示され、ファイルは書き換えられない | なし | 未確認（load_manifest は Parse 誤りを返す。画面の文言は未確認） |
| O5 | プロジェクトでないフォルダー | 開く | プロジェクトでないと表示される | なし | 未確認 |
| O6 | 移動したプロジェクト（元 PDF が元の場所に無い） | 開いて解析 | 支障なく動く（`source/` の写しを使う） | なし | 一致（analyze.rs は `source/` を読む：crates/menreiki-project/src/analyze.rs:42-45） |
| O7 | `decisions.json` が途中で切れている | 開く | 恒常的な誤り表示が出て、判断ファイルは上書きされない | e2e/corrupt-state.spec.ts::truncated decisions show a persistent error and are not overwritten | 一致 |
| O8 | 空の decisions、壊れた entities | 開いて操作 | 上書きされない。壊れていない方は保存が続く | e2e/corrupt-state.spec.ts::an empty decisions file is not overwritten、::corrupt entities are not overwritten while decisions keep saving | 一致 |
| O9 | 状態ファイル無し | 開く | 空から始まり、保存できる | e2e/corrupt-state.spec.ts::a project without state files starts clean and saves | 一致 |
| O10 | 取り込み済み・未解析 | 開く | 解析を促す空の状態が出る | e2e/empty-project.spec.ts::an imported, unanalyzed project shows the analysis empty state | 一致 |
| O11 | `pages/` や `findings/` を手で消した既存プロジェクト | 開く | 欠けていると分かり、再解析を促される | なし | 未確認 |
| O12 | — | 「サンプルを開く」 | 組み込みサンプルが検出結果つきで開く | e2e/sample.spec.ts::the embedded sample opens into review with detections | 一致 |
| O13 | サンプルで判断を入れた後 | もう一度「サンプルを開く」 | サンプルは初期状態に戻ることが事前に分かる | なし | 未確認（毎回消して書き直す：apps/desktop/src-tauri/src/lib.rs:325-340。画面での予告は未確認） |
| O14 | — | 「.mnrk を関連付ける」 | 管理者権限なしで登録され、完了が表示される | なし | 未確認 |
| O15 | `.mnrk` を関連付け済み | エクスプローラーで `project.mnrk` をダブルクリック | そのプロジェクトがレビューで開く | なし | 未確認（initial_project：lib.rs:209-212） |
| O16 | 起動引数がプロジェクトでないパス | 起動 | ホーム画面が出る | なし | 未確認（project_info の誤りを捨てて None：lib.rs:211） |
| O17 | レビュー画面 | 「フォルダーを表示」 | エクスプローラーでプロジェクトフォルダーが選択される。データは変わらない | なし | 未確認 |
| O18 | — | 起動して何もせず閉じる | プロジェクトは変わらない。ウィンドウ位置だけ覚える | なし | 未確認（閉じるとき session.json を書く：lib.rs の save_window_placement） |

## 3. 解析（CLI `analyze`、デスクトップ「解析」「再解析」「このページを再解析」「中止」）

| # | Given | When | Then | 固定する試験 | いまの動き |
|---|---|---|---|---|---|
| A1 | 取り込み済み | `analyze P` | 全ページを描画・OCR・検出し、件数を表示する | cli/analyze.rs::analyze_renders_pages_into_project、cli/findings.rs::full_pipeline_detects_email_in_rendered_document | 一致 |
| A2 | 画像 1 枚（PNG/JPEG）から作ったプロジェクト | analyze | 1 ページの文書として最後まで進む | cli/image.rs::a_single_image_goes_through_the_whole_analysis | 一致 |
| A3 | プロジェクトでないパス | analyze | 失敗する | cli/analyze.rs::analyze_fails_on_missing_project、project/analyze.rs::analyze_requires_an_existing_project | 一致 |
| A4 | 解析済み、判断・辞書・実体あり | 再解析（全体） | 派生物（pages・ocr・findings・renders・output・audit・plan）は作り直され、判断・実体・辞書・手動候補は残る | project/maintenance.rs::clear_analysis_removes_derived_artifacts_but_keeps_the_source、project/decisions.rs::decisions_survive_clear_analysis、project/entities.rs::entities_round_trip_and_survive_clear_analysis、project/manual_findings.rs::manual_findings_survive_re_detection | 一致 |
| A5 | 解析途中 | 「中止」 | 済んだページは有効なまま止まる | project/analyze.rs::cancelling_keeps_finished_pages、project/ocr.rs::ocr_cancel_keeps_finished_pages | 一致 |
| A6 | 中断したプロジェクト | `analyze --resume` | 済んだページを飛ばして続きから | project/analyze.rs::resume_skips_pages_that_already_exist、project/ocr.rs::ocr_resume_skips_pages_that_already_have_results | 一致 |
| A7 | 解析中 | ウィンドウを閉じる／CLI を強制終了 | 次に開いたとき途中であると分かり、再開か再解析ができる | なし | 未確認 |
| A8 | 解析済み | 「このページを再解析」 | そのページだけ作り直し、他は変えない | project/analyze.rs::a_page_selection_re_renders_only_those_pages | 一致 |
| A9 | OCR 言語パック無し | 解析（`--ocr-language ja`） | 代わりの言語で読んだと警告され、画面と監査に印が付く | e2e/ocr-fallback.spec.ts::a fallback OCR run is flagged in the review pane and the audit | 一致（CLI は stderr に warning：apps/cli/src/main.rs の ocr_engine） |
| A10 | 未描画 | `analyze --only ocr` | 描画が無いと分かる | project/ocr.rs::project_without_rendered_pages_yields_zero | 未確認（0 ページで成功扱い。利用者への文言は未確認） |
| A11 | 検出器パックを入れてある | CLI `analyze` | デスクトップと同じくパックの規則も使う | なし | 相違：CLI はパックを読まない（apps/cli/src/main.rs:269-277）。デスクトップは読む（apps/desktop/src-tauri/src/lib.rs:388-409） |
| A12 | 無視リストあり | 解析 | 空白違いでも無視語は候補にならない。分類つきはその分類だけ | project/detect.rs::ignored_terms_are_dropped_regardless_of_ocr_spacing、::a_category_scoped_ignore_only_drops_that_category | 一致 |
| A13 | 再解析中 | 検索する | 進捗・中止・ロックが保たれる | e2e/review.spec.ts::a search during re-analysis keeps progress, cancel, and the locks | 一致 |
| A14 | 書込不可のプロジェクト | 解析 | 書けないと表示され、既存の結果は消えない | なし | 未確認（全体解析は先に clear_analysis で消す：maintenance.rs。消せずに止まる場合の残り方は未確認） |

## 4. 検出器・無視リスト・辞書・パック

| # | Given | When | Then | 固定する試験 | いまの動き |
|---|---|---|---|---|---|
| D1 | — | `list-detectors` | 検出器 ID を 1 行ずつ出す | なし | 未確認 |
| D2 | 新規プロジェクト | `detectors P` | 「all default detectors」 | project/project_settings.rs::a_fresh_project_selects_all_detectors | 一致 |
| D3 | — | `detectors P --set a --set b`、続けて `--all` | 選択が保存され、`--all` で全体に戻る。取り込み元情報は変わらない | project/project_settings.rs::detector_selection_round_trips_and_keeps_the_source、::clearing_the_selection_returns_to_all | 一致 |
| D4 | — | `detectors --set 存在しないID` | 知らない ID だと断られる | なし | 未確認（main.rs はそのまま保存する） |
| D5 | — | `ignore P --add X`、`--add-category C --add-text X`、`--remove X` | 追加・削除され一覧が出る。同じものは二重にならない | なし | 未確認 |
| D6 | — | 辞書に語を追加・削除し再検出 | 語が候補になる／ならなくなる | project/dictionary.rs::dictionary_add_remove_round_trip、::dictionary_terms_become_findings_on_analysis | 一致 |
| D7 | — | 設定でパックを取り込む | 検証して入る。壊れたパックは断られる | なし | 未確認 |
| D8 | パックあり | 削除 | 行の中で確認してから消す | e2e/review.spec.ts::removing a detector pack asks for confirmation in the row first | 一致 |

## 5. レビュー（判断・無視・規則・領域・実体・検索）

| # | Given | When | Then | 固定する試験 | いまの動き |
|---|---|---|---|---|---|
| R1 | 候補あり | 置換を選び値を入れる | 行の中で値を入力できる | e2e/review.spec.ts::a replace decision takes its value right in the candidate row | 一致 |
| R2 | 置換値が空 | 書き出す | プレビューは ■■■、書き出し前に警告 | e2e/review.spec.ts::an empty replacement is previewed as ■■■ and flagged before export | 一致 |
| R3 | 候補を無視した直後 | 状態行の「元に戻す」 | 無視が取り消される | e2e/review.spec.ts::ignoring a finding can be undone from the status bar | 一致 |
| R4 | 未判断候補あり | 一括適用 | 表示中の未判断だけが決まる | e2e/review.spec.ts::bulk apply decides only the shown undecided candidates | 一致 |
| R5 | 判断・規則あり | 「判断と規則を消す」 | 先に確認し、実体は残す | e2e/review.spec.ts::clearing decisions and rules asks first and keeps entities | 一致 |
| R6 | 統合した実体 | 削除 | 確認し、元に戻せる | e2e/review.spec.ts::deleting a merged entity asks first and can be undone | 一致 |
| R7 | 領域規則 | 矩形をクリック → 削除 | 規則が示され、削除は元に戻せる | e2e/review.spec.ts::clicking a region rect reveals its rule; deletion is undoable from the pane | 一致 |
| R8 | 位置不明の候補にマスク | 書き出す | 決定済みに数えず、毎回警告する | e2e/review.spec.ts::a mask on it stays out of decided and warns on every export | 一致 |
| R9 | 位置不明の候補 | 矩形で囲む（同じ矩形を 2 回） | 矩形が保存され、重複しない | project/manual_findings.rs::boxing_a_location_unknown_candidate_stores_the_box、::adding_the_same_box_twice_stores_it_once | 一致 |
| R10 | 判断を変えた直後 | すぐホームへ戻る | 判断が先に保存される。保存失敗なら画面に留まる | e2e/autosave.spec.ts::AC4…、::AC5…、::AC6: a failed write on the way home keeps the reviewer on the screen | 一致 |
| R11 | 保存先が書込不可 | 判断を変える | 保存失敗が表示され、次の成功で消える | e2e/autosave.spec.ts::AC1/AC2: a failed save is shown and cleared by the next good save | 一致 |
| R12 | 解析済み | `search P 語`／画面で検索 | 全ページの出現位置と件数 | cli/apply.rs::search_command_lists_occurrences、project/search.rs::search_enumerates_matches_across_pages | 一致 |
| R13 | 空白だけの検索語 | Enter | 何も起きない | なし | 一致（ReviewView.tsx:2266-2267） |
| R14 | 余白で「ここを検出」 | VLM 未設定／設定済みで失敗 | 任意の VLM を案内／状態行に失敗を出す | e2e/review.spec.ts::detect-here on a blank margin hints…、::detect-here reports a failing configured VLM… | 一致 |
| R15 | 設定ダイアログ | Escape を繰り返す | 1 層ずつ閉じ、フォーカスは中に留まる | e2e/review.spec.ts::settings keeps keyboard focus inside and Escape peels one layer at a time | 一致 |
| R16 | ページ表示 | Ctrl＋ホイール | 拡大縮小する | なし | 未確認（PageViewer.tsx:123） |
| R17 | CLI 利用者 | `findings P` | 全候補とページ・分類と総数 | なし（cli/findings.rs は出力に候補が含まれることのみ） | 一致 |

## 6. ローカル LLM／VLM

| # | Given | When | Then | 固定する試験 | いまの動き |
|---|---|---|---|---|---|
| L1 | LLM 無し（モデル未設定） | LLM／VLM 検出 | 設定ダイアログへ導く | e2e/review.spec.ts::LLM and VLM detection without a model lead to the settings dialog | 一致 |
| L2 | 遠隔端点を設定 | LLM 検出 | 端末外へ送らず、理由を利用者の言語で出す | e2e/review.spec.ts::a remote endpoint is explained in Japanese without the backend text、e2e/language.spec.ts::a remote inference endpoint is explained in English | 一致 |
| L3 | LLM 端点が無い | レビューを開く | 静かなまま（誤りを出さない） | e2e/review.spec.ts::the LLM settings read as optional and stay quiet with no server | 一致 |
| L4 | — | LLM 候補を追加 | 本文に無い語（幻覚）は捨て、候補は助言扱いと分かる | project/llm_detect.rs::model_candidates_are_located_merged_and_hallucinations_dropped、e2e/review.spec.ts::finding rows show their source and mark LLM guesses as advisory | 一致 |
| L5 | CLI、端点無し | `analyze --only llm` | 繋がらないと分かる誤りで止まる | なし | 未確認 |
| L6 | LLM 検出中 | 中止 | 止まり、済んだページの結果は残る | なし | 未確認（Cancelled は 0 として成功扱い：lib.rs:654-656） |

## 7. 適用（CLI `apply`、デスクトップ「適用」）

| # | Given | When | Then | 固定する試験 | いまの動き |
|---|---|---|---|---|---|
| P1 | 解析済み、ポリシーあり | `apply P --policy x.yaml` | 全ページを `renders/` に書き、件数を表示 | cli/apply.rs::apply_command_renders_transformed_pages、project/apply.rs::apply_masks_findings_and_erases_region_on_all_pages | 一致 |
| P2 | 置換文字あり | apply | 指定フォントで描く | project/apply.rs::apply_replaces_text_using_a_real_font | 一致 |
| P3 | 未解析 | apply（解析の前に適用） | 先に解析が要ると分かる言葉で止まる | なし | 未確認（OCR 読込誤りになる：apply.rs:51-52） |
| P4 | 適用済み | もう一度 apply（繰り返し） | 同じ結果になる（元画像から作り直す） | なし | 一致（毎回 `pages/` から描く：apply.rs:72-77） |
| P5 | 適用済み（全 N ページ） | 2 回目の apply を途中で強制終了 | 古いページと新しいページが混ざった出力は書き出されない | なし | 相違：CLI の export は `renders/page-001.png` の有無しか見ず、混ざったまま PDF にする（crates/menreiki-project/src/export.rs:34-51）。デスクトップは失敗時に書き出しを閉じる（ReviewView.tsx:2125-2127）が、この印はメモリーにしか無く、強制終了して開き直したあとに書き出しを止められるかは未確認 |
| P6 | 初回 apply を k ページ目で強制終了 | `export` | 全ページそろっていないと分かる | なし | 相違：最初の欠けで止まり、k ページだけの PDF を黙って出す（export.rs:45-51） |
| P7 | 書込不可 | apply | 書けないと表示される | なし | 未確認 |
| P8 | デスクトップ、適用後に判断を変えた | 書き出し・監査を押そうとする | 再適用するまで押せない | なし | 一致（ReviewView.tsx:2032, 2991, 3049, 3055, 3063） |
| P9 | フォントが無い（既定 `C:\Windows\Fonts\msgothic.ttc` が無い） | 置換を含む apply | フォントが無いと表示される | なし | 未確認 |

## 8. 書き出し（CLI `export`、デスクトップ「PDF を書き出す」「Markdown」「画像」）

| # | Given | When | Then | 固定する試験 | いまの動き |
|---|---|---|---|---|---|
| E1 | 適用済み | `export P` | `output/sanitized.pdf` を描画画像だけから作る | project/export_audit.rs::export_builds_sanitized_pdf_from_renders、cli/export_audit.rs::masked_document_exports_and_passes_audit | 一致 |
| E2 | 解析済み・未適用 | CLI `export`（適用の前に書き出し） | 未加工だと警告されるか、断られる | なし | 相違：`renders/` が無いと元の `pages/` から `sanitized.pdf` を作り、「exported …」だけを表示する（export.rs:34-41、apps/cli/src/main.rs の export）。デスクトップは未適用では押せない（ReviewView.tsx:2991） |
| E3 | 未解析 | export | 先に解析が要ると表示 | なし | 一致（ExportError::NoPages の文言：export.rs:9-10） |
| E4 | — | ページを選んで書き出す／空の選択 | 選んだページだけ。空なら書かない | project/export_audit.rs::export_includes_only_the_selected_pages、::export_with_an_empty_selection_is_no_pages | 一致 |
| E5 | 画像を書き出し済み | 範囲を狭めて再度 | 古いページが残らない | project/export_audit.rs::export_images_copies_selected_pages_and_clears_stale_output | 一致 |
| E6 | 適用済み | `export --format markdown` | 加工後の画像を読む | project/markdown.rs::export_markdown_reads_transformed_pages_not_originals | 一致 |
| E7 | 未判断候補あり | デスクトップで書き出す | 確認ダイアログを経て、件数の警告が出る | なし | 未確認（guardExport：ReviewView.tsx:2193-2200） |
| E8 | 監査していない | 書き出す | 監査を促す | なし | 一致（ReviewView.tsx:2169） |

## 9. 監査（CLI `audit`、デスクトップ「監査」）

| # | Given | When | Then | 固定する試験 | いまの動き |
|---|---|---|---|---|---|
| U1 | 語が残っている | `audit --deny-wordlist` | Fail、終了コード非 0、「共有してはならない」 | cli/export_audit.rs::untouched_document_fails_audit_against_a_wordlist、project/export_audit.rs::audit_fails_when_a_denied_term_is_still_readable | 一致 |
| U2 | 語が消えている | audit | Pass、報告を書く | project/export_audit.rs::audit_passes_when_terms_are_gone_and_uses_policy_terms | 一致 |
| U3 | 領域規則だけ | audit | 領域は確かめていないと明示し、目視を促す | project/export_audit.rs::audit_with_only_region_rules_reports_they_are_not_checked、e2e/audit-region.spec.ts::auditing with only an erase rectangle explains that regions are not checked | 一致 |
| U4 | 確かめる語が無い | audit | ページを読む前に止まり、理由を出す | project/export_audit.rs::audit_without_terms_fails_before_any_page、::no_text_terms_message_names_the_count_and_visual_check | 一致 |
| U5 | 未適用 | audit | ページを読む前に止まる | project/export_audit.rs::audit_without_renders_fails_before_any_page | 一致 |
| U6 | 監査中 | 中止（最初／最後のページ） | 報告を書かない／前の報告を残す。前の判定は表示しない | project/export_audit.rs::audit_cancelled_on_the_first_page_writes_no_report、::audit_cancelled_on_the_last_page_keeps_the_previous_report | 一致 |
| U7 | OCR 言語パック無し | audit で Pass | 代わりの言語で読んだ Pass だと分かる | e2e/ocr-fallback.spec.ts::a fallback OCR run is flagged in the review pane and the audit | 一致（デスクトップ）。CLI は stderr の warning のみ |
| U8 | `--deny-wordlist` のパスが無い | audit | 読めないと表示 | なし | 未確認 |

## 10. 設定・言語・初回

| # | Given | When | Then | 固定する試験 | いまの動き |
|---|---|---|---|---|---|
| S1 | 初回 | 起動 | 初回の注意が出て、確認後は出ない | e2e/review.spec.ts::the usage notice is acknowledged and does not reappear、e2e/language.spec.ts::the first-run notice and home screen render in English | 一致 |
| S2 | — | ホームで言語を変える | UI が切り替わり、`ui_language` だけ保存 | e2e/home.spec.ts::the home language picker switches the UI and saves only ui_language | 一致 |
| S3 | `config.toml` の一項目が型違い（手で編集） | 起動し、言語など何か一つ設定を保存 | 壊れた設定だと知らされ、他の項目（LLM 端点・モデル）は保存で消えない | なし | 相違：一項目でも読めないと全体を既定値にし（apps/desktop/src-tauri/src/settings.rs:81-83）、保存はその既定値で丸ごと書く（settings.rs:85-90）。知らせは無い |
| S4 | — | モデルを保存 | 開き直さずに LLM メニューが戻る | e2e/review.spec.ts::saving a model restores the regular LLM menu items without reopening | 一致 |
| S5 | — | 「ヘルプ」 → 戻る | ホームに戻る | e2e/home.spec.ts::help opens from the home screen and returns to it | 一致 |
| S6 | ホーム | `session.json` が壊れている状態で起動 | 既定の位置で開く | なし | 一致（settings.rs:107-113） |
