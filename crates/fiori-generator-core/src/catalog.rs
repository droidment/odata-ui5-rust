use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ui5_ingest::Ui5Bundle;

use crate::GeneratorError;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FioriTemplate {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub category: String,
    pub floorplan: String,
    pub odata_version: String,
    pub primary_entity_set: String,
    pub default_service_url: String,
    pub has_embedded_metadata: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedFioriTemplate {
    pub template: FioriTemplate,
    pub metadata_xml: Option<String>,
}

const F2358_METADATA_XML: &str =
    include_str!("../../../assets/metadata/inspection_characteristics_metadata.xml");

const F3074A_METADATA_XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<edmx:Edmx Version="4.0" xmlns:edmx="http://docs.oasis-open.org/odata/ns/edmx">
  <edmx:DataServices>
    <Schema Namespace="com.sap.gateway.srvd.ui_insplot_manage.v0001" xmlns="http://docs.oasis-open.org/odata/ns/edm">
      <EntityType Name="InspectionLotType">
        <Key>
          <PropertyRef Name="InspectionLot"/>
        </Key>
        <Property Name="InspectionLot" Type="Edm.String" Nullable="false" MaxLength="12"/>
        <Property Name="Material" Type="Edm.String" MaxLength="40"/>
        <Property Name="MaterialName" Type="Edm.String" MaxLength="80"/>
        <Property Name="Plant" Type="Edm.String" MaxLength="4"/>
        <Property Name="InspectionLotType" Type="Edm.String" MaxLength="8"/>
        <Property Name="InspectionLotStatus" Type="Edm.String" MaxLength="20"/>
        <Property Name="InspectionLotQuantity" Type="Edm.Decimal" Precision="13" Scale="3"/>
        <Property Name="OpenCharacteristicsCount" Type="Edm.Int32"/>
        <Property Name="Criticality" Type="Edm.Int32"/>
        <Property Name="UsageDecisionCode" Type="Edm.String" MaxLength="8"/>
        <Property Name="IsReleased" Type="Edm.Boolean"/>
      </EntityType>
      <Action Name="RecordUsageDecision" IsBound="true">
        <Parameter Name="in" Type="com.sap.gateway.srvd.ui_insplot_manage.v0001.InspectionLotType" Nullable="false"/>
      </Action>
      <Action Name="CancelLot" IsBound="true">
        <Parameter Name="in" Type="com.sap.gateway.srvd.ui_insplot_manage.v0001.InspectionLotType" Nullable="false"/>
      </Action>
      <EntityContainer Name="Container">
        <EntitySet Name="InspectionLots" EntityType="com.sap.gateway.srvd.ui_insplot_manage.v0001.InspectionLotType"/>
      </EntityContainer>
      <Annotations Target="com.sap.gateway.srvd.ui_insplot_manage.v0001.InspectionLotType">
        <Annotation Term="com.sap.vocabularies.UI.v1.HeaderInfo">
          <Record>
            <PropertyValue Property="TypeName" String="Inspection Lot"/>
            <PropertyValue Property="TypeNamePlural" String="Inspection Lots"/>
          </Record>
        </Annotation>
        <Annotation Term="com.sap.vocabularies.UI.v1.SelectionFields">
          <Collection>
            <PropertyPath>Plant</PropertyPath>
            <PropertyPath>Material</PropertyPath>
            <PropertyPath>InspectionLotStatus</PropertyPath>
          </Collection>
        </Annotation>
        <Annotation Term="com.sap.vocabularies.UI.v1.LineItem">
          <Collection>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="InspectionLot"/></Record>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="Material"/></Record>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="Plant"/></Record>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="InspectionLotStatus"/></Record>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="InspectionLotQuantity"/></Record>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="OpenCharacteristicsCount"/></Record>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="UsageDecisionCode"/></Record>
          </Collection>
        </Annotation>
      </Annotations>
    </Schema>
  </edmx:DataServices>
</edmx:Edmx>"#;

const F0842A_METADATA_XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<edmx:Edmx Version="4.0" xmlns:edmx="http://docs.oasis-open.org/odata/ns/edmx">
  <edmx:DataServices>
    <Schema Namespace="com.sap.gateway.srvd.ui_purchaseorder_manage.v0001" xmlns="http://docs.oasis-open.org/odata/ns/edm">
      <EntityType Name="PurchaseOrderType">
        <Key>
          <PropertyRef Name="PurchaseOrder"/>
        </Key>
        <Property Name="PurchaseOrder" Type="Edm.String" Nullable="false" MaxLength="10"/>
        <Property Name="Supplier" Type="Edm.String" MaxLength="10"/>
        <Property Name="SupplierName" Type="Edm.String" MaxLength="80"/>
        <Property Name="PurchasingOrganization" Type="Edm.String" MaxLength="4"/>
        <Property Name="PurchasingGroup" Type="Edm.String" MaxLength="3"/>
        <Property Name="PurchaseOrderNetAmount" Type="Edm.Decimal" Precision="15" Scale="2"/>
        <Property Name="DocumentCurrency" Type="Edm.String" MaxLength="5"/>
        <Property Name="ApprovalStatus" Type="Edm.String" MaxLength="20"/>
        <Property Name="IsApproved" Type="Edm.Boolean"/>
      </EntityType>
      <Action Name="ApproveOrder" IsBound="true">
        <Parameter Name="in" Type="com.sap.gateway.srvd.ui_purchaseorder_manage.v0001.PurchaseOrderType" Nullable="false"/>
      </Action>
      <Action Name="BlockOrder" IsBound="true">
        <Parameter Name="in" Type="com.sap.gateway.srvd.ui_purchaseorder_manage.v0001.PurchaseOrderType" Nullable="false"/>
      </Action>
      <EntityContainer Name="Container">
        <EntitySet Name="PurchaseOrders" EntityType="com.sap.gateway.srvd.ui_purchaseorder_manage.v0001.PurchaseOrderType"/>
      </EntityContainer>
      <Annotations Target="com.sap.gateway.srvd.ui_purchaseorder_manage.v0001.PurchaseOrderType">
        <Annotation Term="com.sap.vocabularies.UI.v1.HeaderInfo">
          <Record>
            <PropertyValue Property="TypeName" String="Purchase Order"/>
            <PropertyValue Property="TypeNamePlural" String="Purchase Orders"/>
          </Record>
        </Annotation>
        <Annotation Term="com.sap.vocabularies.UI.v1.SelectionFields">
          <Collection>
            <PropertyPath>Supplier</PropertyPath>
            <PropertyPath>PurchasingOrganization</PropertyPath>
            <PropertyPath>ApprovalStatus</PropertyPath>
          </Collection>
        </Annotation>
        <Annotation Term="com.sap.vocabularies.UI.v1.LineItem">
          <Collection>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="PurchaseOrder"/></Record>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="SupplierName"/></Record>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="PurchasingOrganization"/></Record>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="PurchaseOrderNetAmount"/></Record>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="DocumentCurrency"/></Record>
            <Record Type="com.sap.vocabularies.UI.v1.DataField"><PropertyValue Property="Value" Path="ApprovalStatus"/></Record>
          </Collection>
        </Annotation>
      </Annotations>
    </Schema>
  </edmx:DataServices>
</edmx:Edmx>"#;

pub fn builtin_templates() -> Vec<FioriTemplate> {
    vec![
        FioriTemplate {
            id: "F2358".to_owned(),
            title: "Master Inspection Characteristics".to_owned(),
            subtitle: "Manage QM master inspection characteristics with unplanned specs & bound release".to_owned(),
            category: "Quality Management".to_owned(),
            floorplan: "List Report / Object Page".to_owned(),
            odata_version: "V4".to_owned(),
            primary_entity_set: "MasterInspCharacteristics".to_owned(),
            default_service_url: "https://sandbox.example.corp/sap/opu/odata4/sap/ui_masterinspchar/srvd/sap/ui_masterinspchar/0001/".to_owned(),
            has_embedded_metadata: true,
        },
        FioriTemplate {
            id: "F3074A".to_owned(),
            title: "Manage Inspection Lots".to_owned(),
            subtitle: "Inspection lot worklist, open characteristic counts, and usage decisions".to_owned(),
            category: "Quality Management".to_owned(),
            floorplan: "Worklist / Object Page".to_owned(),
            odata_version: "V4".to_owned(),
            primary_entity_set: "InspectionLots".to_owned(),
            default_service_url: "https://sandbox.example.corp/sap/opu/odata4/sap/ui_insplot_manage/srvd/sap/ui_insplot_manage/0001/".to_owned(),
            has_embedded_metadata: true,
        },
        FioriTemplate {
            id: "F0842A".to_owned(),
            title: "Manage Purchase Orders".to_owned(),
            subtitle: "Procurement approval worklist with net amount, supplier, and block actions".to_owned(),
            category: "Sourcing & Procurement".to_owned(),
            floorplan: "List Report / Object Page".to_owned(),
            odata_version: "V4".to_owned(),
            primary_entity_set: "PurchaseOrders".to_owned(),
            default_service_url: "https://sandbox.example.corp/sap/opu/odata4/sap/ui_purchaseorder_manage/srvd/sap/ui_purchaseorder_manage/0001/".to_owned(),
            has_embedded_metadata: true,
        },
        FioriTemplate {
            id: "F2343".to_owned(),
            title: "Record Usage Decisions".to_owned(),
            subtitle: "Quality engineer usage decision workbench (requires $metadata upload or Gemini synthesis)".to_owned(),
            category: "Quality Management".to_owned(),
            floorplan: "Worklist / Object Page".to_owned(),
            odata_version: "V4".to_owned(),
            primary_entity_set: "UsageDecisions".to_owned(),
            default_service_url: "https://sandbox.example.corp/sap/opu/odata4/sap/ui_usagedecision/srvd/sap/ui_usagedecision/0001/".to_owned(),
            has_embedded_metadata: false,
        },
    ]
}

/// Extracts a SAP Fiori App ID from either an ID like `F2358` or a Fiori Apps Library URL
/// such as `https://fioriappslibrary.hana.ondemand.com/sap/fix/externalViewer/#/detail/Apps('F2358')/...`.
pub fn extract_fiori_app_id(input: &str) -> String {
    let trimmed = input.trim();
    if let Some(pos) = trimmed.find("Apps('") {
        let rest = &trimmed[pos + 6..];
        if let Some(end) = rest.find('\'') {
            return rest[..end].trim().to_ascii_uppercase();
        }
    }
    if let Some(pos) = trimmed.find("appId=") {
        let rest = &trimmed[pos + 6..];
        let id: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if !id.is_empty() {
            return id.to_ascii_uppercase();
        }
    }
    let candidate = trimmed
        .trim_matches(|c: char| !c.is_ascii_alphanumeric())
        .to_ascii_uppercase();
    if !candidate.is_empty() {
        candidate
    } else {
        trimmed.to_owned()
    }
}

pub fn lookup_fiori_template(id_or_url: &str) -> Option<ResolvedFioriTemplate> {
    let extracted = extract_fiori_app_id(id_or_url);
    let template = builtin_templates()
        .into_iter()
        .find(|t| t.id.eq_ignore_ascii_case(&extracted))?;
    let metadata_xml = match template.id.as_str() {
        "F2358" => Some(F2358_METADATA_XML.to_owned()),
        "F3074A" => Some(F3074A_METADATA_XML.to_owned()),
        "F0842A" => Some(F0842A_METADATA_XML.to_owned()),
        _ => None,
    };
    Some(ResolvedFioriTemplate {
        template,
        metadata_xml,
    })
}

pub fn export_sample_custom_zip(out_zip: &Path) -> Result<PathBuf, GeneratorError> {
    let mut files = BTreeMap::new();
    files.insert(
        "webapp/manifest.json".to_owned(),
        include_bytes!("../../../assets/samples/custom_qm_worklist/webapp/manifest.json").to_vec(),
    );
    files.insert(
        "webapp/i18n/i18n.properties".to_owned(),
        include_bytes!("../../../assets/samples/custom_qm_worklist/webapp/i18n/i18n.properties")
            .to_vec(),
    );
    files.insert(
        "webapp/localService/metadata.xml".to_owned(),
        include_bytes!(
            "../../../assets/samples/custom_qm_worklist/webapp/localService/metadata.xml"
        )
        .to_vec(),
    );
    files.insert(
        "webapp/view/Worklist.view.xml".to_owned(),
        include_bytes!("../../../assets/samples/custom_qm_worklist/webapp/view/Worklist.view.xml")
            .to_vec(),
    );
    files.insert(
        "webapp/view/Object.view.xml".to_owned(),
        include_bytes!("../../../assets/samples/custom_qm_worklist/webapp/view/Object.view.xml")
            .to_vec(),
    );
    files.insert(
        "webapp/controller/Worklist.controller.js".to_owned(),
        include_bytes!(
            "../../../assets/samples/custom_qm_worklist/webapp/controller/Worklist.controller.js"
        )
        .to_vec(),
    );

    let zip_bytes = Ui5Bundle::write_zip_bytes(&files)?;
    if let Some(parent) = out_zip.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out_zip, zip_bytes)?;
    Ok(out_zip.to_path_buf())
}
